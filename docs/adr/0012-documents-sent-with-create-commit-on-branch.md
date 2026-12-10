# ADR-0012: Documents are sent with `createCommitOnBranch`

- **Date:** 2026-12-09
- **Status:** Accepted. Partially supersedes [ADR-0007](0007-documents-as-markdown-in-repo.md) (sending through the Git Data API).

## Context

[ADR-0007](0007-documents-as-markdown-in-repo.md) sends documents through the Git Data API: one blob per changed file, then a tree, a commit and the ref update, at least four calls. If the branch moves between those calls, the ref update fails and the work is redone.

The GraphQL mutation `createCommitOnBranch` takes several file additions and deletions in one call and an `expectedHeadOid`. If the branch head is no longer that commit, it fails with `STALE_DATA` and writes nothing ([reference](https://docs.github.com/en/graphql/reference/commits)). The commit is authored by the token's owner, and the author can't be set.

## Decision

- Sending is one `createCommitOnBranch` with every changed file, and `expectedHeadOid` set to the head seen in the last read of the tree.
- `STALE_DATA` covers the whole branch, and agents commit to it all the time. So, on `STALE_DATA`, the engine reads the tree again (cheap with ETag) and compares the blob `sha` of each file being sent:
  - No file changed: send again with the new head.
  - A file changed: that file is in conflict and the app shows both versions, as ADR-0007 says.
- Sending to a new branch with a PR first creates the branch from the default branch's head, then commits to it.
- Sending is a write queue entry ([ADR-0008](0008-engine-facade-and-replica.md)), with the same states, rollback and reconciliation.

## Alternatives considered

- **Git Data API:** at least four calls per send, and no expected-head check before the last one. Rejected.
- **Contents API (`PUT /contents`):** one commit per file, so a send of three documents makes three commits. Rejected.

## Consequences

- The `STALE_DATA` retry costs a tree read, usually a free `304`.
- [API proof, part 2](../api-proof.md#part-2) measures the cost of `createCommitOnBranch` and its size limit per call.
