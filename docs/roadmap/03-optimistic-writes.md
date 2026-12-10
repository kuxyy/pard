# Milestone 3: Optimistic writes

- **Status:** To do
- **Depends on:** Milestone 2

## Goal

Change issues from the app with the UI responding immediately.

## Deliverables

- Create, edit, change status and priority, comment.
- Create a Project in pard's default for the chosen repositories, add what an imported Project lacks on request, put issues created in pard into the Project, and add new issues from linked repositories on sync, quieted by GitHub's own auto-add ([ADR-0014](../adr/0014-project-home-with-auto-add.md)).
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
- Which Project calls the API allows (create with fields and options, link repositories, enable the built-in workflows) and whether the GitHub App's permissions cover them: an API proof before the Project writes.

## References

- [ADR-0005](../adr/0005-optimistic-writes-without-refetch.md)
