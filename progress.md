# Progress

Session summary: current milestone, what is in progress, next step. The official status lives in the GitHub issues; milestones live in the [roadmap](docs/roadmap/README.md). Whoever closes the session updates this file.

Updated on 2026-12-17.

## Current milestone

[Milestone 12](docs/roadmap/12-planning-and-projects.md): planning on the issue itself, and pard projects. It replaces GitHub Projects ([ADR-0012](docs/adr/0012-issue-carries-its-own-planning.md), [ADR-0013](docs/adr/0013-pard-projects-group-issues.md), both accepted by the owner).

Milestones 1 to 4 and 6 are done. Milestones 5 and 7 to 10 are implemented and wait for their user checks.

## In progress

The integration branch is `kuxyy/project-scope-2`, local only. It holds the Sources redesign and the icons and selection work from `main`. Branches that started from it:

| Branch | Slice |
|---|---|
| `kuxyy/planning-engine` | 1. Planning in the engine |
| `kuxyy/project-sync` | 7. Sync through a private repository, engine and IPC |

Merged: slice 2 (projects in the engine) and slice 3 (pull request state, centered pills) and the first half of slice 4 (sidebar, project editor, Sources as a list of repositories).

## Next step

Audit and merge these two, then the other half of slice 4: status, priority, estimate, milestone and new issue on the native planning. After that, slices 5 and 6, an architecture review, the new sign-in screen (`kuxyy/login-page`), and the pull request (the owner authorized its merge once green, 2026-12-17).

## Waiting for the owner

- A look at the projects, Sources, the sidebar and the light themes in `tauri dev`.
- A week of daily use of the board and the Inbox, and the live checks of pull requests, Actions and releases.

## Notes for the next session

- Real writes for proofs go only to the test Project "teste marco 0" and test issues in `kuxyy/pard`, and are undone. Never set Status to Done there.
- Playwright empties `ui/test-results/` on every run. Screenshots to keep for the owner go to `previews/` (ignored through this clone's `info/exclude`).
- The Figma Starter plan refuses `get_screenshot` once its MCP call limit is reached; use the measurements in [design.md](docs/design.md).
