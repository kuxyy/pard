# Milestone 3: Optimistic writes

- **Status:** Done (2026-12-12)
- **Depends on:** Milestone 2

## Goal

Change issues from the app with the UI responding immediately.

## Deliverables

- Create, edit, change status and priority, comment.
- GitHub Project setup and auto-add, replaced by [milestone 12](12-planning-and-projects.md).
- Write queue in `state.db`, with rollback on rejection and retry on network failure.
- Mutation response written to the cache, no re-fetch.

## How to check

- A network-rejection test rolls the UI back.
- Test: after a confirmed write, `FakeGithub` receives no read of that object.
- Every keyboard action shows on screen in under 50 ms.

## Out of this milestone

- Bulk actions (milestone 4).

## Questions and risks

- Mutations that don't return every field the cache stores. Checked for issue edits, close and reopen, creates, comments and Project field values: each returns them with the right selection ([API proof](../api-proof.md#issue-writes)). A create that timed out is looked up by exact text before it is sent again (decision log, 2026-12-11).

## References

- [ADR-0005](../adr/0005-optimistic-writes-without-refetch.md)
