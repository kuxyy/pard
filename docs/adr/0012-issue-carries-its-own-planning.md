# ADR-0012: The issue carries its own planning

- **Date:** 2026-12-16
- **Status:** Accepted. Replaces ADR-0011 (GitHub Projects as the home of the workflow), removed; its text is in git history.

## Context

Status, priority and cycle used to live in a GitHub Project (v2), because an issue had nowhere else to keep them. An issue then only had a status after something added it to the Project, and that one gap produced most of the setup: an auto-add that worked only with pard open, workflows GitHub lets nobody turn on through its API, a field mapping per Project, and a `project` scope that the usual token of `gh` lacks, so many agents could not move their own issue.

GitHub now keeps planning on the issue itself: issue fields, generally available to personal accounts since [2026-11-11](https://blog.github.com/changelog/2026-11-11-issue-types-and-fields-are-available-for-personal-accounts/), and issue statuses, in public preview since [2026-11-23](https://blog.github.com/changelog/2026-11-23-issue-statuses-and-repository-boards-are-in-public-preview/). The [proof](../api-proof.md#native-issue-planning) showed that everything pard needs works with `repo` access alone.

The goal is an app anyone can use with no setup: sign in, choose repositories, work.

## Decision

1. **Status is the issue's native status**, in GitHub's order. pard sends one only when the user picks it; GitHub's default is Backlog.
2. **Closing and reopening are statuses.** Done and Not planned close the issue, an open status reopens it. pard never offers Duplicate, which needs another issue, or Draft, which GitHub does not document.
3. **Priority and estimate are GitHub's issue fields** Priority and Effort, found by name, with the owner's own options and order. They belong to the repository's owner. When the owner has none, pard says so once, with a link to the settings page where one button creates them. Everything else works without them.
4. **A cycle is a milestone.** The screen says Milestone, and shows its due date. One that covers several repositories is the set of their milestones with the same title.
5. **Status and pull request are separate.** In review works with no pull request. An issue with an open linked pull request shows one chip, whatever its status, saying what that pull request waits for. First match wins: Draft, Checks failed, Changes requested, Conflicts, Checks running, Needs review, Ready to merge, Blocked, and Checking while GitHub has not computed whether it can merge. The Pull requests page uses the same rule.
6. **GitHub Projects are not part of the product.** pard reads them only to copy what is there, once, when the user asks; the permission (`read:project`) is asked at that moment, not at sign-in. The copy never overwrites what an issue already says, and never closes or reopens one. Someone who keeps a Project can turn on GitHub's own "Sync with issue status".
7. **Planning data stays on GitHub**, where agents and the website see it. Custom stages, if asked for, become an issue field. Hosting status or fields ourselves is out.

## Alternatives considered

- **Keep GitHub Projects, with a GitHub Action and a second token to fill the gap:** works with pard closed, but adds a secret and a workflow file to every repository. Rejected as too much setup.
- **Keep both models:** two sources of status, two sets of Readers and writes, and a setting to explain. Rejected.
- **Labels for status and priority:** work for every token, but clutter the repository and have no type or order. Rejected once the native ones were proven.
- **Our own server as the source of truth:** agents, `gh` and the website would see something else, and the owner would pay per user. Rejected, as in [ADR-0001](0001-github-as-backend.md).

## Consequences

- An issue has the right status with pard closed, whoever creates it, and GitHub moves it when a person, an agent or a pull request is linked.
- Reading planning costs nothing extra: it comes in the issues list. One field edit is one point, and 20 edits batch into one.
- **Statuses are fixed.** GitHub's staff [answered](https://github.com/orgs/community/discussions/212171) on 2026-11-19 that they "are fixed to this set". A team with its own statuses loses them in pard.
- **The status API is in preview** and may change. All of it stays behind the GitHub adapter. If GitHub withdraws it, status falls back to labels, with the same screens.
- Sign-in no longer asks for the `project` scope.
- Priority needs one click on GitHub by each owner. pard does not do it: the API asks for the `user` scope, broader than it should request from everyone.

## Amendments

- **2026-12-17:** GitHub Projects left the code. Sign-in asks for `repo read:org`; the copy adds `read:project`. In the copy, each kind (status, priority, milestone, estimate) is on or off and its field is found by name and type, instead of picked from a list.
