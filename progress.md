# Progress

Session summary: current milestone, what is in progress, next step. The official status lives in the GitHub issues; milestones live in the [roadmap](docs/roadmap/README.md). Whoever closes the session updates this file.

Updated on 2026-12-21.

## Current milestone

[Milestone 12](docs/roadmap/12-planning-and-projects.md): planning on the issue itself, and pard projects. It replaces GitHub Projects ([ADR-0012](docs/adr/0012-issue-carries-its-own-planning.md), [ADR-0013](docs/adr/0013-pard-projects-group-issues.md), both accepted by the owner).

Milestones 1 to 4 and 6 are done. Milestones 5, 7 to 10 and 12 are implemented and wait for their user checks.

## In progress

`kuxyy/issue-properties-and-views` (not pushed), the owner's round of 2026-12-21: sign-out when GitHub refuses the refresh (#37), editing in place that asks before dropping text and can be undone, issue properties by key and as pills in a half-screen window, the filter bar with one pill, menus that open from their button (#44), colors for projects and views, a new project named after its repositories, and the curated icon picker (#57).

`views` merged (release v0.2.0): every Keyline icon for projects and views, views keep Timeline and Split, Create view from a project's issues, the filters behind one icon with chips (issues and pull requests), the filter bar across both panes in Split and on Pull requests, and one view button whose menu also holds the priority icon style.

`kuxyy/code-luminosity` (not pushed) gathers the owner's polish round of 2026-12-18: code in rich text above quieter prose (`text/prose`), depth from shadows (`shadow/control`, `shadow/primary`), quieter footer hints, Linux scroll pacing (from `kuxyy/scroll-feel`), narrow-window layouts and one view switch with Timeline and Split, Inbox select all and Shift ranges, issue-row pills like Linear's (PR number, Project, tooltips), and the Actions filter menu and bulk runs. An audit of the branch is being fixed on `kuxyy/audit-fixes-ui` and `kuxyy/audit-fixes-scroll`; then the owner looks in `tauri dev` and a PR opens.

Before it: Nothing open. `kuxyy/app-polish-and-speed` merged: rich text for every GitHub body (`<RichText>`), one Markdown editor with live preview edited in place (CodeMirror 6, ADR-0007 amended), editing a pull request's title and description from pard, only the bundled fonts paint, detail pages hold up in narrow windows, a calmer sidebar hover, and details that open from memory (ADR-0004, ADR-0006, ADR-0008 amended).

## Next step

The owner's checks below. Then [milestone 11](docs/roadmap/11-documents.md), or the first larger change the architecture review proposes: one open page at a time and one command palette for every page.

## Waiting for the owner

- A look at the projects, planning, Sources, the sidebar and the light themes in `tauri dev`.
- Running the copy for real: its preview was proven on a real Project ([api-proof.md](docs/api-proof.md#copy-from-a-github-project)), the write was not.
- A week of daily use of the board and the Inbox, and the live checks of pull requests, Actions and releases.

## Notes for the next session

- `src-tauri/src/display.c` interposes on WebKitGTK 4.1 internals and nothing automated guards it: recheck it by hand on every WebKitGTK upgrade (ADR-0002, display pacing amendment).
- Real writes for proofs go only to the test Project "teste marco 0" and test issues in `kuxyy/pard`, and are undone. Never set Status to Done there.
- Playwright empties `ui/test-results/` on every run. Screenshots to keep for the owner go to `previews/` (ignored through this clone's `info/exclude`).
- The Figma Starter plan refuses `get_screenshot` once its MCP call limit is reached; use the measurements in [design.md](docs/design.md).
