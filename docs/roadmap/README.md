# Roadmap

Milestones in delivery order, one file per milestone. Each milestone ends with an objective check. What is in progress right now is in [progress.md](../../progress.md); what each screen does is in the [PRD](../prd.md).

**How to maintain:** a milestone's status changes here and in its file in the same commit. A new milestone gets an `NN-title.md` file with the same sections. A question that affects one milestone stays in its file; a question that affects several stays below.

| Milestone | Status |
|---|---|
| [0. API proof](00-api-proof.md) | Done (2026-12-08) |
| [0b. Skeleton](00b-skeleton.md) | Done (2026-12-12) |
| [1. Read engine](01-read-engine.md) | Done (2026-12-10) |
| [2. List and detail](02-list-and-detail.md) | Done (2026-12-10) |
| [3. Optimistic writes](03-optimistic-writes.md) | Done (2026-12-12) |
| [4. Palette and bulk actions](04-palette-and-bulk.md) | Done (2026-12-12) |
| [5. Board, cross-project view and personalization](05-board-and-cross-project-view.md) | Implemented, daily-use check pending |
| [6. API proof, part 2](06-api-proof-part-2.md) | Done (2026-12-12) |
| [7. PRs and checks](07-prs-and-checks.md) | Implemented, live check pending |
| [8. Inbox](08-inbox.md) | Implemented, week of use pending |
| [9. Actions](09-actions.md) | Implemented, live check pending |
| [10. Releases](10-releases.md) | Implemented, live check pending |
| [11. Documents](11-documents.md) | To do |

## Implementation contracts for milestones 7–10

Read this section together with the milestone file. The contracts describe observable behavior. Names below identify payloads, leaving Rust spelling and generated TypeScript bindings to implementation. See the [PRD](../prd.md#screens), [API proof](../api-proof.md#part-2) and [Facade](../adr/0008-engine-facade-and-replica.md).

| Producer | Output | Consumers |
|---|---|---|
| [7](07-prs-and-checks.md) | PR summary, review events, head checks, issue links and optional Actions job reference | Issue detail, Inbox and Actions navigation |
| [8](08-inbox.md) | Inbox rows with stable keys, typed targets and local visibility | Inbox list, keyboard actions and navigation |
| [9](09-actions.md) | Run attempts, job steps, log tails and run transitions | Actions, PR detail and Inbox |
| [10](10-releases.md) | Tags, release summaries, draft and publication transitions | Releases and Inbox |

Each producer works with only its declared dependencies. M7 owns the minimal job step lookup and failed-check retry. M9 reuses them and adds logs. M8 accepts run and release fixtures before M9 and M10 supply real data. Each later producer wires its own transitions into Inbox when present. No screen starts a second poll for another screen's data.

### Engine and UI

- Scope keys to the signed-in account. Use repository IDs and stable remote IDs for joins. Display numbers, names and URLs may change. A missing target leaves the row readable with an unavailable action.
- The UI reads summaries from `snapshot`, patches them through `changed { entity, ids }` and local `fetch`, and removes requested IDs absent from a successful complete result. Detail demand carries the target and page cursor to the engine. Only `advance` performs network work. Expose loading, partial, complete and failed reads separately. Keep cached content on failure and discard late pages for a superseded target or revision.
- A Reader returns a batch to the Replica. Keep validators per request scope and page. A `304` preserves rows. Advance the durable watermark only after all required pages succeed. Absence from a partial page never deletes data. Independently changing children have their own freshness checks.
- Send actions through `execute` with target, arguments and relevant base values. Return an action ID after local persistence. A validation failure queues nothing. Queue remote writes in `state.db`, show pending state and retain editable input on rejection. Settle returned objects in `cache.db` without a confirmation read. An empty acknowledgement confirms only the requested operation. Ordinary Readers observe later effects.
- Follow [queue recovery](../adr/0008-engine-facade-and-replica.md) after restart or timeout. Reconcile uncertain non-idempotent writes by identity before retry. If neither success nor absence can be established, expose the unknown outcome and avoid automatic replay.

### Verification

Use an injected clock and `FakeGithub` for the scenarios in each file. Include restart, rejection, lost responses and cache rebuild for the affected state. Extend the [simulated day](../adr/0004-rate-limit-budget.md) with all enabled Readers across ten repositories. Measure freshness from the first remotely observable change to the visible update under normal budget. Exercise background intervals, throttling and recovery separately. Honor server delays and expose stale data while delayed.

Keep the [PRD performance targets](../prd.md#definition-of-done), including visible keyboard feedback under 50 ms and agent changes within 30 s while focused. Measure the 60 s check and 15 s run targets independently.

Check generated IPC with `cargo test -p pard`, engine scenarios with targeted `cargo test -p engine <filter>` and keyboard, focus and visible results with mocked IPC in Playwright. Each milestone's user check covers a real workflow. Keep live API proofs in `scripts/proof/`.

## Open questions

1. **Which date the Projects `updated:` filter uses.** Not proven whether it looks at the item's date or the issue's, because both fell on the same day in the test. If it is the issue's, field changes on old issues escape the filter and the engine re-reads the whole Project (cheap, see the [proof](../api-proof.md#part-1)).
2. **Links without dates.** Re-reading the links of open issues grows with the number of issues. Measure with real volume and consider the timeline events as a signal.
3. **Official MCP and iterations.** The API writes them; still to check whether GitHub's official MCP exposes them to agents.
4. **Rate limit shared with agents.** Proven in [API proof, part 2](../api-proof.md#part-2) (2026-12-12): `gh` and `pard`'s OAuth token spend the same `core` and `graphql` buckets. Projected usage across 10 active repos stays at ~10–13% REST and ~4–8% GraphQL, leaving >70% headroom for agents.
5. **WebKitGTK on Linux.** Scrolling long lists and background blur may be worse than on Windows. Measure in milestones 0b and 2 ([ADR-0002](../adr/0002-tauri-with-rust-engine.md)).
6. **Markdown fidelity in the rich editor.** Tables, raw HTML and line breaks must come back unchanged. Test with this repository's documents before choosing the editor ([ADR-0007](../adr/0007-documents-as-markdown-in-repo.md)).
7. **Name and identity.** The name is `pard` for now, with the header "less noise. more progress." The subheader is "Plan your work. See what needs you next. A keyboard-first GitHub client for developers who work with coding agents." The alpha logo and icon (the `profile` mark) are in `assets/brand/`; they will be refined.
