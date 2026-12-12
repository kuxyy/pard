# Milestone 3: Optimistic writes

- **Status:** Done (2026-12-12)
- **Depends on:** Milestone 2

## Goal

Change issues from the app with the UI responding immediately.

## Deliverables

- Create, edit, change status and priority, comment.
- Create a Project in pard's default for the chosen repositories, add what an imported Project lacks on request, put issues created in pard into the Project, and add every open issue of linked repositories missing from the Project on sync, whatever GitHub's own auto-add does ([ADR-0013](../adr/0013-project-is-the-home-of-the-workflow.md), [ADR-0017](../adr/0017-auto-add-does-not-depend-on-githubs.md)).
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
- Whether GitHub's auto-add can be recognized (ADR-0013 decision 7). Answered ([API proof](../api-proof.md#auto-add)): its items show `github-project-automation[bot]` as creator on the REST items page, but a filter edit is not seen. pard no longer depends on it ([ADR-0017](../adr/0017-auto-add-does-not-depend-on-githubs.md)).
- Which Project calls the API allows and whether the token's scopes cover them. Answered ([API proof](../api-proof.md#create-and-adapt-projects)): creating, adapting and linking work with `repo project`; the built-in workflows cannot be turned on through the API.

## References

- [ADR-0005](../adr/0005-optimistic-writes-without-refetch.md)
