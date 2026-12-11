# Progress

Session summary: current milestone, what is in progress, next step. The official status lives in the GitHub issues; milestones live in the [roadmap](docs/roadmap/README.md). Whoever closes the session updates this file.

Updated on 2026-12-11.

## Current milestone

3. Optimistic writes. Milestones 1 (read engine) and 2 (list and detail) are done.

## State of the branches

- Local `main` holds milestones 1 and 2, ADR-0013 and the UI sharpen pass (contrast, filter menus, number column, `/` key chips, `pard/empty-state` lint).
- Milestone 3 is integrated on the local branch `kuxyy/m3` (from `main`): `kuxyy/m3-proof`, `kuxyy/m3-comments` and `kuxyy/m3-fields` are merged there. Tests: 162 Rust; UI 88 unit and 49 e2e.
- Not pushed: `origin/main` is still at the end of milestone 0b. The repository is private, so CI minutes cost money; push only when the owner asks, and run the CI checks locally.
- `feat/1-finish`, `feat/2-list-detail`, `feat/2-ui-polish`, `kuxyy/feat-5-project-api-proof`, `kuxyy/feat-2-finish` and its child branches (`kuxyy/engine-m2`, `kuxyy/ui-m2`, `kuxyy/ui-markdown-html`, `kuxyy/docs-m2`) are in `main` and can be deleted.

## Done in milestone 1

Readers (issues, Project items, links), Scheduler, Budget with rate limits measured from headers (`rate_usage`) and secondary limits ([ADR-0011](docs/adr/0011-budget-covers-secondary-limits.md)), sign-in with the device flow, token in the keychain, initial read with progress per scope, and the database matching the website read-only (`scripts/proof/db_matches_site.rs`). Details in [api-proof.md](docs/api-proof.md#milestone-1-checks) and the [roadmap](docs/roadmap/01-read-engine.md).

## Done in milestone 2

- In-memory store in the UI (`ui/src/store/`), loaded from `Engine::snapshot()` and patched by `changed { entity, ids }` through `fetch`. Bodies are in the snapshot.
- Issue list grouped by status, filtered by text, label, priority and cycle, virtualized (under 60 rows in the DOM with 2,000 issues). `J`/`K`, arrows, `/`, `Enter`, `Esc`.
- Read-only issue detail with Markdown (`react-markdown` + `remark-gfm`) and the fields beside it. `G I` and `G S`.
- Measured on Windows (Chromium, dev server, 2,000 issues): opening an issue 25 ms (target 100 ms); app offline to list 197 ms (target 1 s).
- Owner's review (2026-12-10): softer list (no row dividers, rounded highlights), detail fields on the page in titled sections instead of a panel, and centered empty states with a drawing. While no read has ended the empty list says "Reading your issues", with the first read's progress in it.
- Icons approved and drawn (`ui/src/icons/`): status, and priority in two styles, lines (default) and bars, switched in the list's Display menu and kept as the first UI preference in `state.db`. Low and medium priority use the theme's grays. Checks will use Lucide.
- Field mapping per Project ([ADR-0013](docs/adr/0013-project-is-the-home-of-the-workflow.md), decision 3): status, priority and cycle found by pard, shown and corrected under each chosen Project, and used by the list, the detail and the cycle filter.
- Status order: list groups follow the Project's Status options.
- Label colors and assignees in the list and the detail.
- Issues of chosen Projects' items from repositories not chosen.
- Project names stored with the chosen Projects and shown.
- GitHub's safe HTML subset in Markdown (`rehype-sanitize`'s default schema), so `<details>` works.

## In progress in milestone 3

- Done on `kuxyy/m3`: the write path (Sender, overlay, rollback, retry with backoff, recover, no re-fetch test) with status and priority changes from `S`/`P` menus; issue comments read and shown in the detail; the API proof of issue writes ([api-proof.md](docs/api-proof.md#issue-writes)).
- Proposed, waiting for the owner: [ADR-0015](docs/adr/0015-confirmed-write-keeps-reader-cursor.md) (a confirmed write does not move a Reader's cursor).
- Decided 2026-12-11: a timed-out create is looked up by exact text before resending.
- Next slices: edit and create issues (`E`, `C`, the new issue into the Project), post comments, then Project writes (ADR-0013). Before the auto-add slice the owner turns on "Auto-add to project" by hand in "teste marco 0" (ADR-0013 decision 7).

## Decided on 2026-12-10, to build in milestone 3

- **Projects as the home of the workflow** ([ADR-0013](docs/adr/0013-project-is-the-home-of-the-workflow.md)): create and adapt Projects, and pard's own auto-add of new issues, with the writes. The API proof is done (issue #5): GitHub's workflows cannot be turned on through the API.

Small follow-ups from the milestone 2 review:

- A Project's mapping is detected once, on its first read, and then kept. A field added to the Project later (a priority, say) stays "not found" until it is chosen by hand, and "None" chosen by hand looks the same as nothing detected.
- The priority field menu also offers the `Status` field.
- `<style>` is removed but its CSS stays as inert text in the description.

Postponed by the owner: opening the app on macOS and Linux, the Linux scroll measurement and timing the initial read.

## Next step

- Milestone 3, second wave: edit and create issues, post comments ([roadmap](docs/roadmap/03-optimistic-writes.md)).

## Notes for the next session

- Real writes for proofs go only to the test Project "teste marco 0" and test issues in `kuxyy/pard`, and are undone. Never set Status to Done there: the Project's workflow closes the issue.
- Playwright empties `ui/test-results/` on every run. Screenshots to keep for the owner go to `previews/` (ignored through this clone's `info/exclude`).
- The Figma Starter plan refuses `get_screenshot` once its MCP call limit is reached; use the measurements in [design.md](docs/design.md).
