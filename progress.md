# Progress

Session summary: current milestone, what is in progress, next step. The official status lives in the GitHub issues; milestones live in the [roadmap](docs/roadmap/README.md). Whoever closes the session updates this file.

Updated on 2026-12-10.

## Current milestone

2. List and detail. Milestone 1 (read engine) is done.

## State of the branches

- Local `main` holds milestone 1 and milestone 2 so far (store, list, detail, navigation, empty states, icons and the Display menu). The full local check passed on it: `cargo fmt --check`, clippy `-D warnings`, `cargo test --workspace` (105 tests); UI lint, typecheck, 52 tests and 31 e2e tests.
- Not pushed: `origin/main` is still at the end of milestone 0b. The repository is private, so CI minutes cost money; push only when the owner asks, and run the CI checks locally.
- `feat/1-finish`, `feat/2-list-detail` and `feat/2-ui-polish` are in `main` and can be deleted.

## Done in milestone 1

Readers (issues, Project items, links), Scheduler, Budget with rate limits measured from headers (`rate_usage`) and secondary limits ([ADR-0011](docs/adr/0011-budget-covers-secondary-limits.md)), sign-in with the device flow, token in the keychain, initial read with progress per scope, and the database matching the website read-only (`scripts/proof/db_matches_site.rs`). Details in [api-proof.md](docs/api-proof.md#milestone-1-checks) and the [roadmap](docs/roadmap/01-read-engine.md).

## Done in milestone 2

- In-memory store in the UI (`ui/src/store/`), loaded from `Engine::snapshot()` and patched by `changed { entity, ids }` through `fetch`. Bodies are in the snapshot.
- Issue list grouped by status, filtered by text, label and priority, virtualized (under 60 rows in the DOM with 2,000 issues). `J`/`K`, arrows, `/`, `Enter`, `Esc`.
- Read-only issue detail with Markdown (`react-markdown` + `remark-gfm`, raw HTML shown as text) and the fields beside it. `G I` and `G S`.
- Measured on Windows (Chromium, dev server, 2,000 issues): opening an issue 25 ms (target 100 ms); app offline to list 197 ms (target 1 s).
- Owner's review (2026-12-10): softer list (no row dividers, rounded highlights), detail fields on the page in titled sections instead of a panel, and centered empty states with a drawing. While no read has ended the empty list says "Reading your issues", with the first read's progress in it.
- Icons approved and drawn (`ui/src/icons/`): status, and priority in two styles, lines (default) and bars, switched in the list's Display menu and kept as the first UI preference in `state.db`. Low and medium priority use the theme's grays. Checks will use Lucide.

## Decided on 2026-12-10, to build

1. **Field mapping per Project** ([ADR-0014](docs/adr/0014-project-home-with-auto-add.md), decision 3): status and cycle found by type, priority by field and option names in several languages, status option meaning by name, all shown and corrected next to the Project. Covers the `Prioridade` field and the cycle filter.
2. **Status order:** store the Project's option order and group the list by it.
3. **Labels and assignees:** keep label colors and assignees, already in the REST answer the reader gets.
4. **Project issues from repositories not chosen:** read their content with the Project's items.
5. **Project names:** store the title with the chosen Project and show it.
6. **Raw HTML in Markdown:** render GitHub's safe subset (`rehype-sanitize`'s default schema), so `<details>` works.
7. **Projects as the home of the workflow** ([ADR-0014](docs/adr/0014-project-home-with-auto-add.md), superseding ADR-0013): create and adapt Projects, and pard's own auto-add of new issues, with the writes in milestone 3. The API proof is done (issue #5): GitHub's workflows cannot be turned on through the API.

Postponed by the owner: opening the app on macOS and Linux, the Linux scroll measurement and timing the initial read.

## Next step

- Items 1 to 6 above, in milestone 2. Then milestone 2 is done.

## Notes for the next session

- Real writes for proofs go only to the test Project "teste marco 0" and test issues in `kuxyy/pard`, and are undone. Never set Status to Done there: the Project's workflow closes the issue.
- Playwright empties `ui/test-results/` on every run. Screenshots to keep for the owner go to `previews/` (ignored through this clone's `info/exclude`).
- The Figma Starter plan refuses `get_screenshot` once its MCP call limit is reached; use the measurements in [design.md](docs/design.md).
