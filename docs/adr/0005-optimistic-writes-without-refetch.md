# ADR-0005: Optimistic writes, write queue, and no re-fetch after confirmation

- **Date:** 2026-12-08
- **Status:** Accepted

## Context

The app applies a change on screen before GitHub responds (optimistic update) to stay under the 50 ms keyboard target. Re-reading the object after every confirmation would double rate-limit cost. At the same time:

- `cache.db` must hold only what came from GitHub ([ADR-0003](0003-sqlite-cache-and-local-state.md)).
- Some actions depend on an earlier one whose id GitHub has not given yet (an edit or a comment on an issue just created).
- GitHub has no idempotency key for creates (issues, comments): after a timeout or lost connection, the app cannot know whether the object was created.
- Advancing a Reader's cursor on a single confirmed write would skip changes others made before that write.

## Decision

1. **Overlay, not write-through.** An action writes only to `write_queue` in `state.db` (storing the base value of every field it changes) and never writes optimistic values to `cache.db`. The Replica overlays pending mutations on top of `cache.db` so the UI updates at once through `changed` ([ADR-0008](0008-engine-facade-and-replica.md)).
2. **Ordered sending.** The Sender drains the queue in order, paced by the Budget ([ADR-0004](0004-rate-limit-budget.md)). The order is strict: every entry is something the user asked for. Label, assignee and planning writes travel up to 20 per request, so even a large copy from a GitHub Project holds the queue for minutes, and what waits already shows on screen.
3. **Confirmation without re-fetch, and without moving Reader cursors.** Every mutation requests the cached fields (including `updatedAt`) in its response. On success, the engine applies the response to `cache.db` (replacing same-or-newer `updatedAt`, since GitHub counts whole seconds) and removes the queue entry, without touching any Reader's cursor. No extra read is issued.
4. **Rejection and conflicts.** Before sending, the Replica compares `cache.db` with the entry's base value; if GitHub changed the field first, GitHub's value wins and the entry is refused. On any 4xx refusal, rollback simply deletes/marks the pending mutation (nothing to restore in `cache.db`) and the UI shows the reason. A change queued on top of a refused one inherits the refused entry's base.
5. **Network failure and `unknown` creates.** Network errors retry with growing backoff. A create (issue, comment) whose answer never arrived (`NoAnswer` or crash while `sending`) becomes `unknown`, holds everything queued after it, and is looked up by exact text/title at 5 s and 30 s before resending (no hidden marker in bodies).
6. **Multi-step creates are chains of queue entries with temporary ids.** An object created in pard has a UI-chosen temporary id (`new-…`) until GitHub answers. Confirming the create rewrites later entries' temporary ids in the same `state.db` transaction and emits `issueCreated`; refusing it refuses the entries that depend on it. An issue is created with its status, priority, estimate, labels and milestone in one call ([ADR-0012](0012-issue-carries-its-own-planning.md)).
7. **Idempotent periodic reads.** Periodic reads exist for what others changed (agents, website, `gh`). When the next regular read brings back an object already stored with the same `updatedAt`, the strictly-newer upsert ignores it and emits no event.

## Alternatives considered

- **Re-fetch after every write:** guarantees the final value, but doubles the cost of every action. Rejected.
- **Wait for GitHub before updating the UI:** breaks the 50 ms target. Rejected.
- **Move the Reader's cursor to the written object's `updatedAt`:** skips other people's changes made earlier in the same window. Rejected.
- **One queue entry per multi-step create:** a mid-chain failure leaves a partial state the entry cannot describe, and retrying would create duplicates. Rejected.
- **Invisible `<!-- pard:… -->` marker for lost creates:** pollutes GitHub bodies. Rejected by the owner in favor of exact-text lookup.

## Consequences

- Every mutation must request all cached fields in its response.
- An engine test (`a_confirmed_write_lands_in_the_cache_and_is_never_read_again`) verifies no read is issued because of a write.
- Because the write changed the object's `ETag`, the next regular periodic read answers `200` (one REST request) instead of a free `304`, with no event emitted.
- An `unknown` create can hold later writes for up to ~30 s.
- A new issue's text, state, labels and assignees cannot change until GitHub assigns its real id (`NotCreatedYet`). Its planning can: the change waits for the create.

## Amendments

- **2026-12-09:** Replaced write-through cache (original points 1 and 4) with the Replica overlay in `state.db` (consolidated from ADR-0008).
- **2026-12-11:** Confirmed writes no longer move Reader cursors and use same-or-newer `updatedAt` (formerly ADR-0015, including the `200` vs `304` factual correction).
- **2026-12-11:** Added multi-step create chains with temporary ids (formerly ADR-0016), exact-text lookup for `unknown` creates/posts, and user vs. background write priority (80/20 split).
- **2026-12-16:** Creating an issue is one call with its planning; the chains that added it to a GitHub Project are gone.
- **2026-12-17:** Background writes and their 80% share are gone with auto-add, the only thing that queued them.
