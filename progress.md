# Progress

Session summary: current milestone, what is in progress, next step. The official status lives in the GitHub issues; milestones live in the [roadmap](docs/roadmap/README.md). Whoever closes the session updates this file.

Updated on 2026-12-12.

## Current milestone

4 (bulk actions), not started. Milestones 1 (read engine), 2 (list and detail) and 3 (optimistic writes) are done.

## State of the branches

- Local `main` holds milestones 1 and 2, ADR-0011 (formerly ADR-0013) and the UI sharpen pass (contrast, filter menus, number column, `/` key chips, `pard/empty-state` lint).
- Milestone 3 is done on the local branch `kuxyy/m3` (from `main`), not yet merged into `main`. Tests: 322 engine and 15 app in Rust; UI 127 unit and 88 e2e.
- Not pushed: `origin/main` is still at the end of milestone 0b. The repository is private, so CI minutes cost money; push only when the owner asks, and run the CI checks locally.
- `feat/1-finish`, `feat/2-list-detail`, `feat/2-ui-polish`, `kuxyy/feat-5-project-api-proof`, `kuxyy/feat-2-finish` and its child branches (`kuxyy/engine-m2`, `kuxyy/ui-m2`, `kuxyy/ui-markdown-html`, `kuxyy/docs-m2`) are in `main` and can be deleted.

## Done in milestone 1

Readers (issues, Project items, links), Scheduler, Budget with rate limits measured from headers (`rate_usage`) and secondary limits ([ADR-0004](docs/adr/0004-rate-limit-budget.md)), sign-in with the device flow, token in the keychain, initial read with progress per scope, and the database matching the website read-only (`scripts/proof/db_matches_site.rs`). Details in [api-proof.md](docs/api-proof.md#milestone-1-checks) and the [roadmap](docs/roadmap/01-read-engine.md).

## Done in milestone 2

- In-memory store in the UI (`ui/src/store/`), loaded from `Engine::snapshot()` and patched by `changed { entity, ids }` through `fetch`. Bodies are in the snapshot.
- Issue list grouped by status, filtered by text, label, priority and cycle, virtualized (under 60 rows in the DOM with 2,000 issues). `J`/`K`, arrows, `/`, `Enter`, `Esc`.
- Read-only issue detail with Markdown (`react-markdown` + `remark-gfm`) and the fields beside it. `G I` and `G S`.
- Measured on Windows (Chromium, dev server, 2,000 issues): opening an issue 25 ms (target 100 ms); app offline to list 197 ms (target 1 s).
- Owner's review (2026-12-10): softer list (no row dividers, rounded highlights), detail fields on the page in titled sections instead of a panel, and centered empty states with a drawing. While no read has ended the empty list says "Reading your issues", with the first read's progress in it.
- Icons approved and drawn (`ui/src/icons/`): status, and priority in two styles, lines (default) and bars, switched in the list's Display menu and kept as the first UI preference in `state.db`. Low and medium priority use the theme's grays. Checks will use Lucide.
- Field mapping per Project ([ADR-0011](docs/adr/0011-project-is-the-home-of-the-workflow.md), decision 3): status, priority and cycle found by pard, shown and corrected under each chosen Project, and used by the list, the detail and the cycle filter.
- Status order: list groups follow the Project's Status options.
- Label colors and assignees in the list and the detail.
- Issues of chosen Projects' items from repositories not chosen.
- Project names stored with the chosen Projects and shown.
- GitHub's safe HTML subset in Markdown (`rehype-sanitize`'s default schema), so `<details>` works.

## Done in milestone 3

- Write queue in `state.db` with the Sender: optimistic changes, rollback with the reason, retry with backoff, recovery on open, no re-fetch after a confirmed write, user writes before background ones (20% of the write share kept for them), and bulk writes batched 20 per aliased GraphQL request (300 adds in about 36 s).
- Issues: status and priority (`S`/`P`), edit (`E`), create (`C`, into the Project with status and priority; a refused create reopens its form), close and reopen (`Shift+C`); comments read, posted, edited and deleted (`R`), with drafts kept. A lost create is looked up by exact text before it is sent again.
- Projects: pard's default Project created from Sources (optionally with the open issues), missing fields added on request, pard's own auto-add of every missing open issue ([ADR-0011](docs/adr/0011-project-is-the-home-of-the-workflow.md)), one source for the initial status (GitHub's "Item added to project" while on, pard's per-Project menu while off), and GitHub's workflows as an optional link in Sources.
- Readers fixed after the review: pull requests move `since`, the ETag is kept only with room left, items shifted mid-read are read again, and a Project read that spans pages starts with a free probe (peak hour REST 244 of 1,500 in the simulated day).
- ADRs consolidated on 2026-12-12 into 11 living ADRs ([docs/adr/README.md](docs/adr/README.md)), absorbing the former 0011, 0012, 0015, 0016 and 0017 and renumbering 0013 → 0011.
- Known gaps: a new Project whose auto-add is turned off before a repository's first read does not get that repository's open issues; a new issue whose status is left to GitHub shows no status until the next read.

## Next step

- The owner reviews milestone 3 on `kuxyy/m3` and decides when to merge it into `main`; a docs cleanup of the ADRs (one living ADR per subject) waits on that branch.
- Then milestone 4, bulk actions ([roadmap](docs/roadmap/README.md)). Also proposed: an optional paid server (GitHub App webhooks for always-on automations and settings sync), to write as a draft ADR.

## Notes for the next session

- Real writes for proofs go only to the test Project "teste marco 0" and test issues in `kuxyy/pard`, and are undone. Never set Status to Done there: the Project's workflow closes the issue.
- Playwright empties `ui/test-results/` on every run. Screenshots to keep for the owner go to `previews/` (ignored through this clone's `info/exclude`).
- The Figma Starter plan refuses `get_screenshot` once its MCP call limit is reached; use the measurements in [design.md](docs/design.md).
