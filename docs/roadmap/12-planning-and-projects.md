# 12. Planning on the issue, and pard projects

**Status:** implemented, the owner's check pending.

**Goal:** pard works with no setup and no GitHub Project. The decisions are in [ADR-0012](../adr/0012-issue-carries-its-own-planning.md) and [ADR-0013](../adr/0013-pard-projects-group-issues.md).

## Slices

Each one leaves a working app.

| Slice | Delivers |
|---|---|
| 1. Planning in the engine | Reads status, priority, effort and milestone with the issue; reads their options; writes and creates them; `FakeGithub` behaves like GitHub |
| 2. Projects in the engine | pard projects in `state.db`, with their rules and IPC |
| 3. Pull request state | One chip per issue with an open pull request, the same groups in the list, centered text in every pill |
| 4. Screens | List, board, detail, new issue, palette and sidebar use 1 and 2; a screen to create and edit projects; Sources becomes a list of repositories |
| 5. Copy from a GitHub Project | A preview, then one-time writes to the issues |
| 6. Removal | GitHub Projects code, screens, proofs, docs and the `project` scope leave |
| 7. Sync | Projects in the user's private `pard-data` repository |

## Check

- Automated: every rule in the two ADRs has a test that fails when the rule is broken, every changed line is covered, and the simulated day stays under 30%.
- User: sign in with an account that has no GitHub Project, choose a repository, and plan a day's work. Then let an agent create and move an issue with pard closed, and see it right on opening.

## Out of scope

- Custom statuses, a hosted sync and charging for it.
