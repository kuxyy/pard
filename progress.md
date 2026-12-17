# Progress

Session summary: current milestone, what is in progress, next step. The official status lives in the GitHub issues; milestones live in the [roadmap](docs/roadmap/README.md). Whoever closes the session updates this file.

Updated on 2026-12-16.

## Current milestone

Milestones 1–4 and 6 are done. Milestones 5 and 7–10 are implemented and await their user checks. See the [roadmap](docs/roadmap/README.md).

## State of the branches

- PR #14 merged into `main` at `caa6e12`. The integration branch for milestones 4 and 5 is `kuxyy/m4-m5`.
- The app is exercised offline against FakeGithub and mocked IPC. No live GitHub write proof was run for milestones 4 and 5.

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
- Known gaps: a new issue whose status is left to GitHub shows no status until the next read.

## Milestones 4 and 5

- Command palette, keyboard selection, bulk status, priority, issue state, label and assignee actions. Bulk status on 50 of 2,000 issues measured 22.8 ms median in Chromium on Windows.
- Shared list and board filters, keyboard moves, drag and drop, per-Project workflow targeting and virtualized columns.
- Live preview of built-in and custom themes, token editing and JSON import with contrast checks. UI and mono fonts are independent. Appearance is stored in `state.db`.
- New lint coverage for keyboard actions, IPC, semantic tokens and offline boundaries. The UI suite passed 251 unit and 116 browser tests.

## Done in milestone 6

- Live API proof part 2 (`scripts/proof/api_proof_part2.rs`) run on 2026-12-12 with `pard`'s OAuth device-flow token, `gh` running concurrently on the same account, a throwaway repository (`kuxyy/pard-api-proof-m6`), 10 active account repositories, and 10 large public repositories.
- Answered every Part 2 question in [api-proof.md](docs/api-proof.md#part-2) and recorded large-repo / multi-repo safeguards for milestones 7–11 (use `If-None-Match` on `/notifications`, explicit `HEAD` + `Range: bytes=start-end` for job log tails, `docs/` subtree `git/trees/{sha}?recursive=1`, light PR rollups with adaptive page size on huge repos, and `ETag` + active-status polling instead of `created>=` for runs).

## Milestones 7–10

The integration branch `kuxyy/contracts-m7-m10` brings together PRs, checks, Inbox, Actions and Releases, including the post-integration audit fixes. Offline verification passed `cargo fmt`, `cargo clippy -- -D warnings`, 448 engine unit + 31 integration tests, 24 app tests, 336 UI unit tests and 162 browser tests. The unified simulated day peaked at 173 REST requests and 1,148 GraphQL points per hour across ten repositories.

## App shell (branch `kuxyy/app-shell`)

- The top bar is replaced by a left sidebar: pages (Inbox, Issues, Pull requests, Releases, Actions, Documents as "Soon") at the top, utilities at the bottom, sync stats behind an `i` popover and the first read as an overlay popover. `G L` opens the list.
- Shortcuts live in `ui/src/shortcuts/registry.ts` and show in tooltips, never inside buttons; screen hints sit in a footer bar. Themed scrollbars and elevation shadow tokens from the Figma kit.
- New lint rules: `pard/one-shell`, `pard/scrollbar-styles`, `pard/shortcut-in-tooltip`, `pard/no-native-title`, `pard/shortcuts-module`.
- Owner check in the real window: sidebar, popovers, shadow strength and the scrollbar thumb in the Ayu themes.

## Visual foundation (branch `kuxyy/visual-foundation`)

- Generated Pard themes, Pard Dark the default in the UI, engine and window; eight new color tokens, derived for older stored themes.
- Scale tokens (type, radius, motion, sizes), Inter as the default UI font, monospace only for code and git, each held by a new lint.
- Shared surface and motion recipes, the content card in the shell, a context menu on issue and pull request rows, and the theme generator editor in Appearance.
- Documented in [design.md](docs/design.md) and [ADR-0009](docs/adr/0009-visual-identity-and-themes.md).

## Project as the scope of navigation (branch `kuxyy/project-scope`, #41)

- ADR-0011 amended on 2026-12-15: two layers (account → Project), every chosen repository linked to a Project, auto-add always on.
- Sidebar lists the chosen Projects plus "All issues"; a Project shows its items and every issue of its linked repositories, with Overview (readme, editable), Issues and its GitHub views as tabs.
- Sources asks each chosen repository for its Project (new or existing); older unlinked repositories show "Needs a Project".
- The engine reads Project views, readme and short description with the layout, and writes the readme and repository links optimistically.
- Live API proof pending: `scripts/proof/project_views.rs` needs a token with the `project` scope.

## Sources in layers (branch `kuxyy/project-scope-2`)

- Sources rebuilt: a card per section, each source on one line, and a chosen Project's settings in a panel that folds ([design.md](docs/design.md#component-measurements)). Awaits the owner's visual check.

## Planning on the issue itself (draft)

- [ADR-0012](docs/adr/0012-issue-carries-its-own-planning.md) is **Proposed**: GitHub's native issue status instead of GitHub Projects, and pard projects as local groupings. Nothing is implemented; it waits for the owner's decision. Proof in [api-proof.md](docs/api-proof.md#native-issue-planning).

## Next step

The owner's visual check of the visual foundation in `tauri dev`, then fine-tuning the light themes. After that, exercise the PR, Actions and Releases workflows in the app and use the Inbox and board for a week. See the user checks in each milestone file.

## Notes for the next session

- Real writes for proofs go only to the test Project "teste marco 0" and test issues in `kuxyy/pard`, and are undone. Never set Status to Done there: the Project's workflow closes the issue.
- Playwright empties `ui/test-results/` on every run. Screenshots to keep for the owner go to `previews/` (ignored through this clone's `info/exclude`).
- The Figma Starter plan refuses `get_screenshot` once its MCP call limit is reached; use the measurements in [design.md](docs/design.md).
