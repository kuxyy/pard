# Polling

Current intervals, conditional-probe strategy, and idle rate-limit cost for every periodic Reader.

- **Policy & pacing:** [ADR-0004](adr/0004-rate-limit-budget.md) (30% primary target = 1,500/h; automatic `stretch` up to 16× when spend > 30% or account remaining < 30%).
- **Sync mechanics:** [architecture.md](architecture.md#sync) | **Live API proofs:** [api-proof.md](api-proof.md)
- **Enforced by:** `crates/engine/tests/idle_reader_budget.rs` and `crates/engine/tests/simulated_day.rs`

## Reader schedule & idle cost

Measured over **10 active repositories + 1 Project + 1 stuck Actions run** (focused / background). Free means `If-None-Match` (`304 Not Modified`) spends `0` primary REST/GraphQL quota.

| Reader | Scope | Focused | Background | Idle strategy | Idle cost / h (focused / bg) | Notes & proof |
|---|---|---|---|---|---|---|
| **Issues** | Per repo | 25 s | 5 min | REST `since` + last-page `ETag` (`304`) | 0 / 0 | [Sync](architecture.md#sync) |
| **Comments** | Per repo | 25 s | 5 min | REST `since` + last-page `ETag` (`304`) | 0 / 0 | [Sync](architecture.md#sync) |
| **Project items & title** | Per Project | 25 s | 5 min | REST Project probe `…/projectsV2/{n}` (`304`); `200` refreshes `title` (0 GQL) and checks items | 0 / 0 | [Project probe](api-proof.md#project-probe), [Proof B](api-proof.md#idle-probe-proofs-issue-31) |
| **Project fields probe** | Per Project | 25 s | 5 min | REST `…/projectsV2/{n}/fields` `ETag` (`304`) | 0 / 0 | [Proof B](api-proof.md#idle-probe-proofs-issue-31) |
| **Project workflows** | Global (all chosen Projects) | 10 min | 60 min | Batched GraphQL `nodes(ids:)` workflows-only query (1 pt for all Projects); also read at once on focus return from a Project's Workflows page, when Sources opens and from "Refresh workflows" | 6 / 1 GQL | Workflows move no `ETag` ([Proof B](api-proof.md#idle-probe-proofs-issue-31), issue #35) |
| **Actions runs (active)** | Per repo | 10 s | 5 min | REST `ETag` (`all`, `in_progress`, `queued`) | 0 / 0 | Active while any run is in progress/queued ([Part 2](api-proof.md#part-2)) |
| **Actions runs (idle)** | Per repo | 25 s | 5 min | REST `ETag` (`all`, `in_progress`, `queued`) | 0 / 0 | [Part 2](api-proof.md#part-2) |
| **Stuck run jobs** | Per stuck run | 5 min | 5 min | REST `…/attempts/{n}/jobs` page-1 `ETag` (`304`) | 0 / 0 | After 30 min without transition ([Proof A](api-proof.md#idle-probe-proofs-issue-31)) |
| **Actions workflows** | Per repo | 10 min | 60 min | REST page-1 `ETag` (`304`, ≤100 workflows) | 0 / 0 | Drops `ETag` if >1 page |
| **PR checks** | Global (account) | 50 s | 10 min | Batched GraphQL `nodes(ids:)` (50 PRs/pt) | 72 / 6 GQL | Check completion moves no `updatedAt`/`/events` ([Part 2](api-proof.md#part-2)) |
| **PR list** | Per repo | 25 s | 10 min | REST `/pulls?sort=updated&per_page=1` `ETag` (`304`) before GraphQL | 0 / 0 | [Part 2](api-proof.md#part-2) |
| **Notifications** | Global (account) | 60 s* | 5 min* | REST `If-None-Match` (`304`) | 0 / 0 | *Floored by GitHub's `X-Poll-Interval` ([Part 2](api-proof.md#part-2)) |
| **Links** | Global (account) | 10 min | 60 min | Aliased GraphQL sized to cached open issues (`ceil(sum(first)/50)`) | 24 / 4 GQL | Skips repos with 0 open issues ([Proof C](api-proof.md#idle-probe-proofs-issue-31)) |
| **Planning definitions** | Global (all chosen repositories) | 60 min | 6 h | One aliased GraphQL query, 1 pt for all; no probe a `repo` token can use; also on refresh and on an unknown option | 1 / 0.2 GQL | [ADR-0012](adr/0012-issue-carries-its-own-planning.md) |
| **Releases / Tags / Milestones** | Per repo | 10 min | 60 min | Per-page REST `ETag` (`1..=N`, `304`) | 0 / 0 | Drops `ETag` only on exact multiples of 100 ([Proof D](api-proof.md#idle-probe-proofs-issue-31)) |
| **Project sync** | One file, only when turned on | 60 s | 10 min | REST `ETag` on `contents/projects.json` (`304`) | 0 / 0 | [Projects sync file](api-proof.md#projects-sync-file). While the file does not exist yet each read is a `404`, 1 request |
| **Documents** *(M11, planned)* | Per repo | — | — | REST subtree `git/trees/{sha}?recursive=1` `ETag` (`304`) | 0 / 0 | Not built yet ([Part 2](api-proof.md#part-2)) |

## Totals (10 repos + 1 Project + 1 stuck run)

- **Idle focused (`idle_reader_budget`):** `0` REST / `102` GraphQL pts/h (`2.0%` of 5,000).
- **Idle background (`idle_reader_budget`):** `0` REST / `11` GraphQL pts/h (`0.2%` of 5,000).
- **Simulated 24h peak (`simulated_day`):** `135` REST (`2.7%`) / `114` GraphQL pts/h (`2.3%`); peak minute `115` REST / `16` GraphQL.
- **Secondary-limit note:** Focused idle Readers make ~166 conditional REST requests/min across 10 repos (83 from `Runs`, 24 each from `Issues`, `Comments`, and `PR list`, plus 5 from `Project` probes), well under GitHub's 900/min secondary cap even if `304`s count toward it.
