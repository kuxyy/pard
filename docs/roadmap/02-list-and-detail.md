# Milestone 2: List and detail

- **Status:** To do
- **Depends on:** Milestone 1

## Goal

First usable screen: browse issues by keyboard only.

## Deliverables

- In-memory store in the UI, loaded at start and patched by `changed` events.
- List grouped by status, with filters, virtualized.
- Issue detail (Markdown description, read-only for now).
- Navigation with `J`/`K`, `Enter`, `Esc`, `G` + letter.
- Icon curation and our own status and priority drawings ([design.md › Icons](../design.md#icons)).

## How to check

- Open an issue in under 100 ms with 2,000 issues in the database.
- Open the app and see the list in under 1 s, offline.
- List scrolling measured on Linux (WebKitGTK).

## Out of this milestone

- Writes of any kind.

## Questions and risks

- Webview performance on Linux (open question 5).

## References

- [ADR-0006](../adr/0006-ui-reads-from-memory.md)
- [design.md](../design.md)
