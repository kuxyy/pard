# ADR-0005: Optimistic writes, with no re-fetch after confirmation

- **Date:** 2026-12-08
- **Status:** Accepted. Partially superseded by [ADR-0008](0008-engine-facade-and-replica.md) (points 1 and 4) and [ADR-0015](0015-confirmed-write-keeps-reader-cursor.md) (point 3, the cursor).

## Context

The app applies a change on screen before GitHub responds (an optimistic update). The question was whether, after confirmation, the app should re-read the object from GitHub, spending rate limit for nothing.

## Decision

1. An action writes the change to the cache and an entry to the `write_queue` (in `state.db`) with the previous state. The UI updates at once through the `changed` event.
2. A worker sends the queue in order.
3. **Success:** the mutation response (GraphQL) or the `PATCH`/`POST` response (REST) already carries the updated object, with `updatedAt`. The engine writes that response to the cache, advances the reader's cursor and removes the queue entry. No re-fetch.
4. **Rejection:** the engine restores the previous state, the UI rolls back and shows the reason.
5. **Network failure:** the entry stays in the queue and is retried with growing backoff. The UI shows there is a pending change.
6. When the next periodic read brings the same object with the same `updatedAt` already stored, the engine ignores it and emits no event.

Periodic reads exist only for what others changed: agents, the website, `gh`.

## Alternatives considered

- **Re-fetch after every write:** guarantees the final value, but doubles the cost of every action. Rejected.
- **Wait for the response before changing the UI:** simple and always right, but breaks the 50 ms target. Rejected.

## Consequences

- Every mutation the app uses must ask, in its response, for the fields the cache stores (to be checked in [API proof, part 2](../api-proof.md#part-2)).
- An engine test checks that, after a confirmed write, `FakeGithub` receives no read of that object.
