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
| `kuxyy/project-copy` | 5, second half. The screen that copies planning from a GitHub Project |
| `kuxyy/projects-removal` | 6. GitHub Projects leave the code |

Merged: slices 1 (planning in the engine), 2 (projects in the engine), 3 (pull request state, centered pills), 4 (every screen), 7 (project sync) and the engine of 5 (the copy).

## Next step

Audit and merge these. After that an architecture review, the new sign-in screen (`kuxyy/login-page`), and the pull request (the owner authorized its merge once green, 2026-12-17).

## Waiting for the owner

- A look at the projects, planning, Sources, the sidebar and the light themes in `tauri dev`.
- The copy from a real GitHub Project: its queries pass GitHub's schema check, but no token with `read:project` was at hand to see a real answer.
- A week of daily use of the board and the Inbox, and the live checks of pull requests, Actions and releases.

## Notes for the next session

- Real writes for proofs go only to the test Project "teste marco 0" and test issues in `kuxyy/pard`, and are undone. Never set Status to Done there.
- Playwright empties `ui/test-results/` on every run. Screenshots to keep for the owner go to `previews/` (ignored through this clone's `info/exclude`).
- The Figma Starter plan refuses `get_screenshot` once its MCP call limit is reached; use the measurements in [design.md](docs/design.md).
