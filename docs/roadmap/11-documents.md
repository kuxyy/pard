# Milestone 11: Documents

- **Status:** To do
- **Depends on:** Milestone 6

## Goal

Read and edit the repository's documents in a rich editor, in the same place the agents read them.

## Deliverables

- Tree of the `.md` files in the chosen folder per repository (default `docs/`).
- Rich editor with Markdown as the source of truth, also for issue descriptions and comments.
- Draft in `state.db` on every keystroke; send writes one commit with all changed files.
- Conflict: if the `sha` changed since the draft, show both versions.

## How to check

- Edit this repository's `docs/prd.md` from the app only.
- Opening and saving without edits doesn't change a single byte of this repository's documents.

## Out of this milestone

- Real-time collaboration and comments on documents.

## Questions and risks

- Markdown fidelity in the rich editor (open question 6).

## References

- [ADR-0007](../adr/0007-documents-as-markdown-in-repo.md)
