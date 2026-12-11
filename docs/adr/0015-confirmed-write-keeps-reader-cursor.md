# ADR-0015: A confirmed write does not move a Reader's cursor

- **Date:** 2026-12-11
- **Status:** Accepted (2026-12-11). Partially supersedes [ADR-0005](0005-optimistic-writes-without-refetch.md) (point 3, the cursor).

## Context

[ADR-0005](0005-optimistic-writes-without-refetch.md) point 3 says that on success the engine writes GitHub's answer to the cache, advances the reader's cursor and removes the queue entry. The first writes (an issue's status and priority in a Project, milestone 3) showed that the cursor cannot move for one write:

- The Project items Reader reads `items?q=updated:>=<day>`, a whole day at a time, with an `ETag`. A cursor moved to the write's `updatedAt` would skip what others changed earlier that day and was not read yet.
- The issues Reader reads `since` a time. The same holds: moving it past one written issue skips the others changed before it.

Point 6 already covers what the cursor move was for: when the next read brings the written object with the `updatedAt` the cache holds, the newer-only upsert changes nothing and no event is sent.

## Decision

1. A confirmed write writes GitHub's answer to the cache and removes the queue entry. It does not touch any Reader's cursor.
2. The next periodic read may bring the written object again. The write changed the object on GitHub, so that read's `ETag` no longer matches: it answers `200` (one REST request) instead of a free `304`. That is the read that runs anyway, with no request added for the write, and it makes no event (point 6).
3. The answer to pard's own write replaces a stored copy with the same `updatedAt`, since GitHub's `updatedAt` counts whole seconds and two writes in one second share it (`scripts/proof/set_item_field.rs`). Reads keep the strictly-newer rule.

## Alternatives considered

- **Move the cursor to the written object's `updatedAt`:** skips other people's changes from before the write. Rejected.
- **Move the cursor only when nothing else changed since it:** needs a read to know, which is the re-fetch ADR-0005 avoids. Rejected.

## Consequences

- No read is made because of a write: the "no re-fetch" test (`a_confirmed_write_lands_in_the_cache_and_is_never_read_again`) checks it.
- A later read repeats the written object with no event (`a_later_read_of_the_written_item_reports_nothing`); it costs the regular read's request, a `200` where nothing else changed would have been a free `304`.
