# ADR-0008: A passive engine behind a small facade, and a Replica that overlays pending mutations

- **Date:** 2026-12-09
- **Status:** Accepted

## Context

The engine facade and Replica have two callers: `src-tauri` in production and the engine tests with `FakeGithub`. Both cross the same seam under these constraints:

- Clock and ids are injected (architecture rule 9): a simulated-day test must run deterministically without real time.
- Optimistic writes must not write unconfirmed values into `cache.db` ([ADR-0003](0003-sqlite-cache-and-local-state.md), [ADR-0005](0005-optimistic-writes-without-refetch.md)).
- In SQLite WAL mode, a transaction cannot be atomic across two files (`cache.db` and `state.db`), yet confirming a write touches both.

## Decision

### 1. The engine is passive: the caller drives time

The engine spawns no task of its own. `src-tauri` calls `advance` in a loop, sleeping until `next_wake` or until an action or focus change wakes it.

```rust
impl Engine {
    pub fn open(cfg: Config, deps: Deps) -> Result<Engine, OpenError>;    // Deps { github, clock }
    pub fn with_ids(self, ids: Arc<dyn IdGenerator>) -> Self;             // tests; random ids by default
    pub fn snapshot(&self) -> Result<Snapshot, ReadError>;
    pub fn fetch(&self, req: Fetch) -> Result<Fetched, ReadError>;        // ids, large content, full-text search
    pub fn execute(&self, action: Action) -> Result<ActionId, ActionError>;
    pub fn subscribe(&self) -> Receiver<Event>;
    pub async fn advance(&self, attention: Attention) -> Advanced;       // { next_wake, spent }
}
```

Invariants, part of the interface:

- `execute` never touches the network; it returns after the write queue entry commits to `state.db`.
- One `advance` runs at a time; a second concurrent call returns at once with no work.
- `snapshot` reads the write queue once, before the cache, so a write confirmed meanwhile never shows its old value. Issues, comments, releases, tags, milestones and planning then come from one read transaction on `cache.db`; pull requests, Actions and the Inbox are read right after it, and a write in between reaches the UI through its own `changed`.
- Events are coalesced per `advance` and per `execute`: one `changed { entity, ids }` per entity, with each id once.

### 2. The Replica overlays pending mutations on remote values

- `cache.db` holds only what GitHub returned; nothing optimistic is written to it.
- Pending mutations live in `write_queue` (`state.db`). Each keeps the base value of every field it changes.
- Visible value = remote value + pending mutations applied in order. Rollback removes/marks the pending mutation; there is nothing to restore in `cache.db`.
- Readers never write SQL directly (they return a `RemoteBatch`); the Sender never decides a rollback (it classifies GitHub's answer and calls `settle`).
- Strictly-newer reads are enforced in SQL via `INSERT … ON CONFLICT(node_id) DO UPDATE … WHERE excluded.updated_at > <table>.updated_at RETURNING node_id`, so only rows that changed emit events.

### 3. The write queue has states, and no step spans two files

```text
pending → sending → confirmed → removed
             ├─ 4xx ──────→ rejected → removed (rollback event)
             ├─ network error → pending (backoff)
             └─ timeout/NoAnswer → unknown → lookup → confirmed (found) | pending (not found)
```

Confirming a mutation takes three ordered, crash-safe steps:

1. `state.db`: mark the entry `confirmed` and store the response body (and rewrite any dependent entries' temporary ids in the same transaction).
2. `cache.db`: upsert the response (same-or-newer `updated_at`).
3. `state.db`: delete the entry.

On `open` (and at the start of every send), any `confirmed` entry finishes steps 2–3 and any `sending` entry becomes `unknown` (or retries if idempotent), so nothing is lost or sent twice.

## Alternatives considered

- **An active engine with its own tasks:** tests would depend on `tokio::time::pause()`, task ordering, and test-only `wait_idle()` hooks, fighting rule 9. Rejected.
- **Write-through Replica** (writing optimistic values to `cache.db`): every remote read would have to re-apply pending mutations, rollback would have to write back, and deleting `cache.db` with pending writes would show wrong values. Rejected.

## Consequences

- A pending title edit reaches full-text search only when confirmed.
- The UI swaps temporary ids for `node_id` on `issueCreated` ([ADR-0005](0005-optimistic-writes-without-refetch.md), [ADR-0006](0006-ui-reads-from-memory.md)).
- Crash recovery between each of the three confirmation steps is covered by automated tests.

## Amendments

- **2026-12-12:** Consolidated SQLite/writer/documents details into [ADR-0003](0003-sqlite-cache-and-local-state.md), confirmed libraries into [ADR-0002](0002-tauri-with-rust-engine.md), and folder layout into [architecture.md](../architecture.md#folders), keeping this ADR focused on the passive facade and Replica.
- **2026-12-17:** Decision 1 gains a second loop. `advance` holds the scheduler for a whole cycle, network included, so a click (a PR detail, an Actions run) waited for it. What a click asks for is now queued in `sync::shared` and served by `Engine::serve_demands`, which `src-tauri` runs in its own loop, woken as soon as a demand arrives (two PR reads and the Actions reads at once, paced by the same Budget, whose holds and spend `advance` publishes and takes). The inputs the UI sets while a cycle runs (visible PRs, known agents, refresh, sources) wait in the same place for the next cycle. The engine still spawns no task. Architecture rule 13.
- **2026-12-17:** Said how `snapshot` reads: the queue first, and which entities share the read transaction.
