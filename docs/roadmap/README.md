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
| [7. PRs and checks](07-prs-and-checks.md) | To do |
| [8. Inbox](08-inbox.md) | To do |
| [9. Actions](09-actions.md) | To do |
| [10. Releases](10-releases.md) | To do |
| [11. Documents](11-documents.md) | To do |

## Open questions

1. **Which date the Projects `updated:` filter uses.** Not proven whether it looks at the item's date or the issue's, because both fell on the same day in the test. If it is the issue's, field changes on old issues escape the filter and the engine re-reads the whole Project (cheap, see the [proof](../api-proof.md#part-1)).
2. **Links without dates.** Re-reading the links of open issues grows with the number of issues. Measure with real volume and consider the timeline events as a signal.
3. **Official MCP and iterations.** The API writes them; still to check whether GitHub's official MCP exposes them to agents.
4. **Rate limit shared with agents.** Proven in [API proof, part 2](../api-proof.md#part-2) (2026-12-12): `gh` and `pard`'s OAuth token spend the same `core` and `graphql` buckets. Projected usage across 10 active repos stays at ~10–13% REST and ~4–8% GraphQL, leaving >70% headroom for agents.
5. **WebKitGTK on Linux.** Scrolling long lists and background blur may be worse than on Windows. Measure in milestones 0b and 2 ([ADR-0002](../adr/0002-tauri-with-rust-engine.md)).
6. **Markdown fidelity in the rich editor.** Tables, raw HTML and line breaks must come back unchanged. Test with this repository's documents before choosing the editor ([ADR-0007](../adr/0007-documents-as-markdown-in-repo.md)).
7. **Name and identity.** The name is `pard` for now, with the header "less noise. more progress." The subheader is "Plan your work. See what needs you next. A keyboard-first GitHub client for developers who work with coding agents." The alpha logo and icon (the `profile` mark) are in `assets/brand/`; they will be refined.
