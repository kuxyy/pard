# ADR-0007: Documents are Markdown files in the repository, edited in a rich editor

- **Date:** 2026-12-08
- **Status:** Accepted (2026-12-09). The editor choice depends on the round-trip test in milestone 11.

## Context

The owner wants a documents screen where Markdown is rendered and edited in place. The documents that matter most (PRD, ADRs, architecture) are the ones agents read, so they must live where agents already look.

Where to store them on GitHub:

| Option | For | Against |
|---|---|---|
| `.md` files in the repository | Agents already read them; history per commit; review through PRs; atomic multi-file commits via `createCommitOnBranch` | Every send is a commit |
| Repository wiki | Made for documents | No REST or GraphQL API (only `git clone`); agents don't read it by default |
| Discussions | GraphQL API, comments | Not a document; no tree, no version history |
| Gists | Simple | Outside the repository; unrelated to the project |

## Decision

- Documents are the `.md` files of a chosen folder per repository (default `docs/`).
- The draft is saved in `state.db` on every keystroke (debounced).
- **Sending uses one GraphQL `createCommitOnBranch` mutation** with every changed file and `expectedHeadOid` set to the head seen in the last read of the tree, queued as a regular write queue entry ([ADR-0008](0008-engine-facade-and-replica.md)).
  - On `STALE_DATA` (agents commit to the branch all the time), the engine re-reads the tree (cheap with ETag) and compares each edited file's blob `sha`: if none changed, it retries with the new head; if a file changed, that file is in conflict and the app shows both versions.
  - Sending to a new branch with a PR first creates the branch from the default branch's head, then commits to it.
- A ProseMirror-based rich editor (Tiptap or Milkdown), with Markdown as the source of truth. The same editor serves issue descriptions and comments.
- The editor is chosen by a round-trip test: opening and saving this repository's documents (with tables and code blocks) without editing must not change a single byte.

## Alternatives considered

- **Git Data API (blob + tree + commit + ref):** at least four calls per send, and no expected-head check before the last one. Rejected.
- **Contents API (`PUT /contents`):** one commit per file, so sending three documents makes three commits. Rejected.

## Consequences

- If no editor passes the round-trip test, the screen falls back to Markdown with a side-by-side preview, without in-place editing.
- Conflicts: if a file's `sha` changed since the draft, the app never overwrites it and shows both versions.
- A `STALE_DATA` retry costs one tree read (usually a free `304`).
- [API proof, part 2](../api-proof.md#part-2) measures the cost of `createCommitOnBranch` and its size limit per call.

## Amendments

- **2026-12-09:** Replaced sending through the Git Data API with GraphQL `createCommitOnBranch` and `STALE_DATA` tree-check retry (formerly ADR-0012).
