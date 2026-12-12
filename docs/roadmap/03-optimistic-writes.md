# Milestone 3: Optimistic writes

- **Status:** In progress
- **Depends on:** Milestone 2

## Goal

Change issues from the app with the UI responding immediately.

## Deliverables

- Create, edit, change status and priority, comment.
- Create a Project in pard's default for the chosen repositories, add what an imported Project lacks on request, put issues created in pard into the Project, and add new issues from linked repositories on sync, except those GitHub's own auto-add covers ([ADR-0013](../adr/0013-project-is-the-home-of-the-workflow.md)).
- Write queue in `state.db`, with rollback on rejection and retry on network failure.
- Mutation response written to the cache, no re-fetch.

## How to check

- A network-rejection test rolls the UI back.
- Test: after a confirmed write, `FakeGithub` receives no read of that object.
- Every keyboard action shows on screen in under 50 ms.

## Out of this milestone

- Bulk actions (milestone 4).

## Questions and risks

- Mutations that don't return every field the cache stores. Checked for issue edits, close and reopen, creates, comments and Project field values: each returns them with the right selection ([API proof](../api-proof.md#issue-writes)). Still open: how the Sender recovers a create that timed out (proposed there).
- Whether GitHub's auto-add can be recognized (ADR-0013 decision 7). Answered ([API proof](../api-proof.md#auto-add)): its items show `github-project-automation[bot]` as creator on the REST items page; turning the workflow off and on moves its `updatedAt`, but editing its filter does not, so a filter edit is not seen (decision log, proposed to the owner).
- Which Project calls the API allows (create with fields and options, link repositories, enable the built-in workflows) and whether the GitHub App's permissions cover them: an API proof before the Project writes.

## References

- [ADR-0005](../adr/0005-optimistic-writes-without-refetch.md)
