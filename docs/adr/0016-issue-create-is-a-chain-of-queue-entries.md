# ADR-0016: Creating an issue is a chain of queue entries with temporary ids

- **Date:** 2026-12-11
- **Status:** Proposed (draft by the milestone 3 slice 3 worker; the owner decides).

## Context

[ADR-0013](0013-project-is-the-home-of-the-workflow.md) decision 5 has pard create an issue into the first chosen Project that links its repository. GitHub needs three requests for that, each with an id the one before returns ([api-proof.md](../api-proof.md#issue-writes)): `createIssue` (without `projectV2Ids`, which adds the item later and unseen), `addProjectV2ItemById`, then `updateProjectV2ItemFieldValue` for Status and priority. [ADR-0005](0005-optimistic-writes-without-refetch.md) wants the new issue on screen at once, before any of them answers, and [ADR-0008](0008-engine-facade-and-replica.md) wants every change to go through the write queue, with the overlay showing it, and the Sender settling one entry at a time, in order. A create may also be carried out by GitHub with no answer reaching pard, and is never sent twice blindly (decision log, 2026-12-11).

## Decision

1. A create is several write queue entries, queued in one `state.db` transaction: `CreateIssue`, then, with a Project, `AddToProject` and one `SetItemOption` per field set. They go in queue order like any entries.
2. Until GitHub answers, the new issue and its item have temporary ids: the issue's is chosen by the UI (`new-` and a random UUID), so the issue the UI puts in its store at once is the one the engine's overlay shows; the item's is the issue's with `:item`. The issue's number is 0.
3. When an entry that makes an object is confirmed, the later entries that named its temporary id are rewritten with GitHub's id in the same transaction as step 1 of the confirmation, so a crash never leaves an entry naming an id that is gone. The UI hears `issueCreated { temporary_id, node_id }` before the `changed` that removes the temporary issue, and moves what pointed at it.
4. A refused create refuses, in the same transaction, the entries that needed it. The Sender never sends an entry that still names a temporary id it depends on.
5. A create with no answer is `unknown` and holds everything queued after it, whatever it touches, until a lookup settles it: found, it is confirmed with what the lookup returned; not found at 5 s and 30 s after the send, it is sent again.

## Alternatives considered

- **One entry for the whole chain**, with the Sender running the three requests in a row: a failure in the middle leaves a state the entry cannot describe (created, not added), and its retry would create again.
- **Engine-chosen temporary ids returned by `execute`:** the UI would show the issue only after the command answers, or would have to swap ids it already showed.
- **Hold only the entries that depend on an `unknown` create:** keeps unrelated changes moving, but lets later entries pass an earlier one, which the queue's order promises never to do.

## Consequences

- The new issue shows within one render (about 22 ms with 2,000 issues on the dev server, `ui/e2e/issue-write.spec.ts`) and keeps its place and focus when it takes its number.
- An `unknown` create can hold every later change for up to about 30 s.
- A new issue cannot be edited, closed or moved until GitHub gives it its number: the engine refuses (`NotCreatedYet`) and the UI says so.
