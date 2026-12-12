# Milestone 4: Palette and bulk actions

- **Status:** Done (2026-12-12)
- **Depends on:** Milestone 3

## Goal

Every action reachable without a mouse, for one issue or many.

## Deliverables

- Command palette (`Ctrl+K`) with every action.
- Multi-select (`X`, `Shift`) and bulk actions.

## How to check

- Every PRD action reachable without a mouse.
- A bulk action on 50 issues shows on screen in under 50 ms.

On Windows with Chromium, the Playwright test in `ui/e2e/bulk-actions.spec.ts` measured a 22.8 ms median from Enter to the DOM update for 50 issues in a 2,000-issue list (five trials, Vite, three workers).

## Out of this milestone

- Board (milestone 5).

## Questions and risks

- Large batches and the write rate limit.

## References

- [prd.md › Keyboard](../prd.md#keyboard)
