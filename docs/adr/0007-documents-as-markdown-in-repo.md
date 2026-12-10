# ADR-0007: Documents are Markdown files in the repository, edited in a rich editor

- **Date:** 2026-12-08
- **Status:** Accepted (2026-12-09). The editor choice depends on the round-trip test in milestone 11. Partially superseded by [ADR-0012](0012-documents-sent-with-create-commit-on-branch.md) (sending through the Git Data API).

## Context

The owner wants a documents screen where Markdown is rendered and edited in place. The documents that matter most (PRD, ADRs, architecture) are the ones agents read, so they must live where agents already look.

Where to store them on GitHub:

| Option | For | Against |
|---|---|---|
| `.md` files in the repository | Agents already read them; history per commit; review through PRs; the Git Data API writes several files in one commit | Every send is a commit |
| Repository wiki | Made for documents | No REST or GraphQL API (only `git clone`); agents don't read it by default |
| Discussions | GraphQL API, comments | Not a document; no tree, no version history |
| Gists | Simple | Outside the repository; unrelated to the project |

## Decision

- Documents are the `.md` files of a chosen folder per repository (default `docs/`).
- The draft is saved in `state.db` on every keystroke. **Send** writes one commit through the Git Data API, with all changed files together, on the default branch or on a new branch with a PR (chosen at send time).
- A ProseMirror-based rich editor (Tiptap or Milkdown), with Markdown as the source of truth. The same editor serves issue descriptions and comments.
- The editor is chosen by a round-trip test: opening and saving this repository's documents (with tables and code blocks) without editing must not change a single byte.

## Consequences

- If no editor passes the round-trip test, the screen falls back to Markdown with a side-by-side preview, without in-place editing.
- Conflicts: if the file's `sha` changed since the draft, the app doesn't overwrite it and shows both versions.
