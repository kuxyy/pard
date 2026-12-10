# ADR-0003: SQLite in two files: a disposable cache and local state

- **Date:** 2026-12-08
- **Status:** Accepted. Removes the "nothing GitHub doesn't store" principle from the initial scope. Amended by [ADR-0008](0008-engine-facade-and-replica.md): no operation depends on an atomic commit across the two files.

## Context

The initial scope forbade storing any data GitHub doesn't store. The rule guaranteed the database could be deleted without loss, but it blocked useful features: snoozing and muting notifications, comment and document drafts, saved views, themes. The owner decided the rule only held the product back.

The cache needs queries with filters and grouping over thousands of rows, full-text search and transactions for the write queue.

## Decision

SQLite, two files per account:

- `cache.db`: only what comes from GitHub. Can be deleted and rebuilt at any time.
- `state.db`: only what the app knows (write queue, snooze, mute, drafts, preferences, themes). Sync never deletes it.

Tables in [architecture.md](../architecture.md#data-model).

## Alternatives considered

- **One file, with tables flagged as local:** simpler, but deleting the cache becomes a selective operation that one day deletes what it shouldn't. Rejected.
- **Storing local state on GitHub (labels, hidden fields, gists):** keeps the old rule, but pollutes the repository and spends rate limit. Rejected.
- **Embedded NoSQL (document or key-value: sled, redb, PoloDB):** storing each issue as a whole document looks natural, because the API returns JSON. But the screens are queries that cross entities: issues grouped by a Project field, filtered by label and cycle, with counts per status, and PRs by check state. In a document store, every filter and index would be hand-written in code. SQLite gives `JOIN`, `GROUP BY`, indexes and FTS5 out of the box, has transactions for the write queue, and is still a single file with no server. Where keeping raw JSON helps (API responses for debugging), SQLite stores it in a `JSON` column. Rejected.

## Consequences

- What lives only in `state.db` is invisible to agents and to the website. That is accepted for snooze, mute, drafts, themes and preferences; data agents need goes to GitHub.
- Losing `state.db` loses drafts. Backup comes later.
