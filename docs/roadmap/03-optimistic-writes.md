# Milestone 3: Optimistic writes

- **Status:** To do
- **Depends on:** Milestone 2

## Goal

Change issues from the app with the UI responding immediately.

## Deliverables

- Create, edit, change status and priority, comment.
- Write queue in `state.db`, with rollback on rejection and retry on network failure.
- Mutation response written to the cache, no re-fetch.

## How to check

- A network-rejection test rolls the UI back.
- Test: after a confirmed write, `FakeGithub` receives no read of that object.
- Every keyboard action shows on screen in under 50 ms.

## Out of this milestone

- Bulk actions (milestone 4).

## Questions and risks

- Mutations that don't return every field the cache stores.

## References

- [ADR-0005](../adr/0005-optimistic-writes-without-refetch.md)
