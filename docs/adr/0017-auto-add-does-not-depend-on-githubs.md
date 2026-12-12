# ADR-0017: pard's auto-add does not depend on GitHub's

- **Date:** 2026-12-11
- **Status:** Accepted (2026-12-11), decided by the owner. Supersedes [ADR-0013](0013-project-is-the-home-of-the-workflow.md) decision 7.

## Context

[ADR-0013](0013-project-is-the-home-of-the-workflow.md) decision 6 has pard add to a chosen Project every open issue of its linked repositories that the Project lacks. Decision 7 had pard learn, per repository, whether GitHub's own "Auto-add to project" workflow covers it, and stay out of the covered ones: an item whose creator is `github-project-automation[bot]` marked its repository covered, and an issue still outside the Project one sync cycle after pard saw it marked it not covered. What was learned was kept in `state.db` and forgotten when the workflow's id or dates changed.

The API proof ([api-proof.md](../api-proof.md#auto-add)) and a review of the slice found that this learning drops issues for good in realistic cases:

- **Sub-issues.** "Auto-add sub-issues to project", on in every new Project, adds sub-issues through the same bot. The links Reader runs every 10 minutes (1 hour in the background), so a sub-issue's item is often read before pard knows it is a sub-issue, and the repository is marked covered.
- **Filter edits.** Editing the workflow's filter changes none of its `id`, `createdAt` or `updatedAt`, so a repository marked covered stays covered after GitHub stops adding its issues.
- **Old issues.** The cache has no `created_at`, so an old issue commented on after the workflow was set up looks new, and in a covered repository it is never added.

`addProjectV2ItemById` is idempotent: adding an issue already in the Project answers the item already there ([api-proof.md](../api-proof.md#issue-writes-through-the-adapter)).

## Decision

1. **pard does not depend on GitHub's auto-add and does not try to stay out of what it covers.** After each sync, every open issue of a linked and chosen repository that is missing from the Project is queued at once. Nothing about GitHub's "Auto-add to project" workflow is read for this, and nothing about it is stored.
2. **An add GitHub already made settles pard's.** Before sending, the Sender checks the cache: an issue already in the Project confirms the add with the cached item and no call. If GitHub adds it between that check and the send, GitHub's answer names the existing item. Either way there is one item.
3. **"Item added to project" is still read**, only to decide whether pard sets the Project's first status on the items it adds. That status is a default: when GitHub already holds a status for the item, GitHub's stays and pard's leaves the queue without a refusal.
4. **GitHub's auto-add is optional.** It only helps issues enter the Project while pard is closed, which matters when agents read the Project. pard's settings say so next to the link to the Project's Workflows page.

## Alternatives considered

- **Keep decision 7's learning, fixing each case:** waiting for the links Reader before learning from an item, reading the workflow's filter (the API does not expose it), storing `created_at`. Each fix adds state or calls, and the filter edit cannot be seen at all. Rejected.
- **Wait one sync cycle before adding while GitHub's auto-add is on, without storing coverage:** no issue is lost, but every new issue waits a cycle for a saving of one write per issue that GitHub would add anyway, and pard still has to read and reason about the workflow. Rejected by the owner in favor of adding at once.

## Consequences

- Fewer states and no lost issues: sub-issues, filter edits, old issues and several workflows need no special case.
- When GitHub's auto-add covers a repository, pard may send an add for an issue GitHub adds a few seconds later. The add is idempotent and is usually settled from the cache without a call; at worst it costs one batched write.
- The REST items page's `creator` and `created_at` are no longer read, and no learning is kept in `state.db`.
