# Milestone 2: List and detail

- **Status:** Done (2026-12-10)
- **Depends on:** Milestone 1

## Goal

First usable screen: browse issues by keyboard only.

## Deliverables

All complete.

- In-memory store in the UI, loaded at start and patched by `changed` events.
- List grouped by status, with filters, virtualized.
- Issue detail (Markdown description, read-only for now).
- Navigation with `J`/`K`, `Enter`, `Esc`, `G` + letter.
- Icon curation and our own status and priority drawings ([design.md › Icons](../design.md#icons)).
- Each chosen Project's fields mapped to status, priority and cycle, with the status order and option meaning, found by pard and corrected next to the Project ([ADR-0013](../adr/0013-project-is-the-home-of-the-workflow.md), decision 3).

Also added on 2026-12-10:

- The mapping shown under each chosen Project, and a cycle filter in the list.
- List groups in the Project's Status option order.
- Label colors and assignees.
- Issues of a chosen Project's items from repositories not chosen.
- Project names, stored with the chosen Projects.
- GitHub's safe HTML subset in Markdown (`<details>` works).

## How to check

- Open an issue in under 100 ms with 2,000 issues in the database. Measured on 2026-12-10 in `ui/e2e/issue-detail.spec.ts` (Chromium, Vite dev server, Windows): 25 ms from the `Enter` keydown to the detail in the DOM, 25 ms to the next frame.
- Open the app and see the list in under 1 s, offline. Measured on 2026-12-10 in the same file, with the snapshot from the IPC mock and every request outside the dev server refused: the first row 197 ms after navigation with 2,000 issues; the list renders 58 ms after the snapshot answers. The engine reads that snapshot in about 20 ms (decision log, 2026-12-10).
- List scrolling measured on Linux (WebKitGTK). Postponed by the owner on 2026-12-10: no Linux machine for now; it does not hold the milestone.

## Out of this milestone

- Writes of any kind.

## Questions and risks

- Webview performance on Linux (open question 5).

## References

- [ADR-0006](../adr/0006-ui-reads-from-memory.md)
- [design.md](../design.md)
