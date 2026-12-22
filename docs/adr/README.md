# Decisions

All project decisions live here. An unanswered question goes to the [roadmap](../roadmap/README.md#open-questions) or to an issue with the `decision` label.

**How to maintain**

- **One ADR per topic.** An architecture decision, or one that changes a PRD principle, becomes an ADR (`NNNN-title.md`, sequential numbering) with Context, Decision, Alternatives considered and Consequences.
- **Edit in place, log in `## Amendments`.** When an accepted decision is adjusted later, update the ADR directly so its `## Decision` always reflects the current truth, and add a dated bullet to the `## Amendments` appendix at the bottom of that ADR. Do not create a new ADR just to patch an existing one; full history lives in git.
- **Decision log for small, standing decisions only.** A smaller decision (a UI rule, a tool, a process) becomes one concise row (at most two sentences) in the **Decision log**, with date and where the detail lives. Remove or update rows when superseded; the log is not a changelog (code changes go in commits).
- **Delete what no longer holds.** An ADR that another replaces is removed, with one line left in the index.
- Every new ADR also goes into the **Index**.

## ADR index

| ADR | Status | Last amended |
|---|---|---|
| [ADR-0001: GitHub is the whole backend](0001-github-as-backend.md) | Accepted (2026-12-08) | 2026-12-16 |
| [ADR-0002: Tauri 2 with a Rust engine and a React UI](0002-tauri-with-rust-engine.md) | Accepted (2026-12-08) | 2026-12-09 |
| [ADR-0003: SQLite in two files: a disposable cache and local state](0003-sqlite-cache-and-local-state.md) | Accepted (2026-12-08) | 2026-12-16 |
| [ADR-0004: GitHub's rate limit is a budget with a 30% target and secondary-limit pacing](0004-rate-limit-budget.md) | Accepted (2026-12-08) | 2026-12-13 |
| [ADR-0005: Optimistic writes, write queue, and no re-fetch after confirmation](0005-optimistic-writes-without-refetch.md) | Accepted (2026-12-08) | 2026-12-17 |
| [ADR-0006: The UI reads from an in-memory store, patched by engine events](0006-ui-reads-from-memory.md) | Accepted (2026-12-08) | 2026-12-10 |
| [ADR-0007: Documents are Markdown files in the repository, edited in a rich editor](0007-documents-as-markdown-in-repo.md) | Accepted (2026-12-09) | 2026-12-09 |
| [ADR-0008: A passive engine behind a small facade, and a Replica that overlays pending mutations](0008-engine-facade-and-replica.md) | Accepted (2026-12-09) | 2026-12-12 |
| [ADR-0009: Our own visual identity, with generated themes, design tokens and user-chosen fonts](0009-visual-identity-and-themes.md) | Accepted (2026-12-09) | 2026-12-14 |
| [ADR-0010: Open source under AGPL-3.0-only](0010-open-source-agpl.md) | Accepted (2026-12-09) | 2026-12-12 |
| ADR-0011 | Removed (2026-12-16), replaced by ADR-0012; text in git history | — |
| [ADR-0012: The issue carries its own planning](0012-issue-carries-its-own-planning.md) | Accepted (2026-12-16) | 2026-12-17 |
| [ADR-0013: A pard project only groups issues, on the user's side](0013-pard-projects-group-issues.md) | Accepted (2026-12-16) | — |

## Decision log

| Date | Decision | Detail |
|---|---|---|
| 2026-12-21 | A refresh GitHub refuses signs the person out and says why on the sign-in page; a GitHub that cannot be reached keeps the session and is retried in the background, from 30 s apart up to 5 min. | [architecture.md](../architecture.md) |
| 2026-12-21 | Text edited in place never blocks the app: the sidebar and the property keys stay alive, every way out asks only when typed text would be lost, the title has its own undo, and `Ctrl+Z` after a save puts the saved text back once. Save, Cancel and the question float at the top of the page and move nothing. | [design.md](../design.md) |
| 2026-12-21 | Every menu, popover or drop-down a button opens is placed by the pure `placeBox` through one hook (`usePlacement`) and grows from its button; CSS never sets `--surface-origin`. | [architecture.md](../architecture.md) |
| 2026-12-21 | A project or a saved view takes an optional color by name: eight `hue/*` theme tokens, checked at 3:1 on built-in and generated themes only (an imported theme is never refused over them). The engine keeps a color it does not know. A new project's name follows its repositories until the person types one. | [design.md](../design.md) |
| 2026-12-21 | The icon picker shows 40 suggested icons, then 21 groups curated by hand and ordered by how likely a software project is to use them; inside a group, distinct drawings come before their variants. A search is one flat grid. | [design.md](../design.md) |
| 2026-12-19 | A project's or a saved view's icon is the name of any Keyline drawing (the whole plain set, about 2,650, in `ui/src/icons/keyline-catalogue.json`, loaded on its own chunk), kept as text; the engine checks only that it looks like a name, and the first twelve project names (`Cube`, `Rocket`…) read as their Keyline drawing. A saved view opens in any of the four views (List, Board, Timeline, Split). The issue list's and the Pull requests page's filters sit behind one filter icon (`FilterMenu`), with a chip per filter on, and a `+` beside the issue filters creates a view from what is on screen. In Split and on the Pull requests page the filter bar spans both panes and the list's column grows with the window. The four views are one button with a menu at the right of the issue filter bar, and the Display menu's priority icon choice is a split row at its bottom (2026-12-20). | [design.md](../design.md#icons), [PRD](../prd.md#screens) |
| 2026-12-19 | Project-focused sidebar and saved views: utilities move into the `pard` brand menu, `Workspace` is collapsible with customizable optional modules (`More` drawer), projects expand into `Issues` + pinned views, and pinning/favoriting a view places it inside its project rather than a separate Favorites tab. | [PRD](../prd.md#screens), [design.md](../design.md#component-measurements) |
| 2026-12-18 | The Timeline view sits an issue on its milestone's due date, the only date an issue has (ADR-0012); a start date or a bar waits for GitHub to give issues one. Split shows both panes from a 960 px workspace and one at a time below. | [design.md](../design.md) |
| 2026-12-16 | A bulk change names the option ("High", "In review") and each repository resolves it to its own id. If one lacks it, nothing is sent and the message names that repository. | [PRD](../prd.md#keyboard) |
| 2026-12-16 | A superseded ADR is deleted and its number not reused; git keeps the text. | This file |
| 2026-12-17 | The warm-up reads the whole detail of the open PRs on screen and the 30 latest, and the jobs of the 30 latest runs, in the background (`nodes(ids:)` batches of ten, one point each), inside the Budget; opening any of them asks nothing (architecture rule 14). | [ADR-0004](0004-rate-limit-budget.md), [ADR-0006](0006-ui-reads-from-memory.md) |
| 2026-12-17 | A click never waits (architecture rule 13): demands are served by `Engine::serve_demands` in their own loop, and a pull request's whole detail is one query, fresh while its `detail_updated_at` equals the PR's `updated_at`. | [ADR-0008](0008-engine-facade-and-replica.md), [ADR-0006](0006-ui-reads-from-memory.md) |
| 2026-12-14 | A custom theme keeps the theme generator's inputs (base, accent, contrast) next to its colors. The UI computes the colors and the engine only stores both; editing a color by hand drops the inputs. | [design.md](../design.md#themes) |
| 2026-12-14 | Issue and pull request rows open one generic context menu (right click, `Shift+F10` or the menu key) whose entries are pure functions per row kind; its actions are the same writes as the keyboard's, plus open on GitHub and copy. | [design.md](../design.md#component-measurements) |
| 2026-12-12 | M7 owns shared check and job references. M8 consumes engine transitions for local alerts. M9 and M10 supply their own transitions without adding Inbox polls. | [Implementation contracts](../roadmap/README.md#implementation-contracts-for-milestones-710) |
| 2026-12-11 | Refused issue creates persist across restarts until retried (`Enter` reopens the form) or discarded (`Delete` with confirmation); other refusals clear on the next start. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-11 | Keyboard shortcuts in detail/list: `E` edits title/body (each changed text is its own write), `Shift+C` closes/reopens (reading the Shift key, never Caps Lock), `R` focuses the comment box (draft saved in `state.db`), `Ctrl/Cmd+Enter` submits. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-11 | The UI shows an optimistic preview before `changed` arrives and protects it against older in-flight fetches. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-11 | Issues and comments Readers advance `since` with pull requests too, keep only the last page's `ETag` when it has room left and `since` did not move, and hold `since` when an edit shifts an item mid-read. | [architecture.md](../architecture.md#sync) |
| 2026-12-10 | Read-only issue details render Markdown with `react-markdown`, `remark-gfm`, `rehype-raw` and `rehype-sanitize`'s default schema (GitHub's safe HTML subset); links do not navigate the webview. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-10 | Navigation keys: `G I` opens the issue list, `G S` opens Sources (1 s chord timeout, ignored while typing); in detail, `Esc` returns preserving focus/filters/scroll and `J`/`K` step through issues. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-10 | Priority icon style (`lines` or `bars`) is stored in `state.db`'s `preference` table under `priority_icons` (default `lines`). | [design.md](../design.md#approved-2026-12-10) |
| 2026-12-10 | Brand copy and icon: app named `pard`, header `"less noise. more progress."`, subheader `"Plan your work. See what needs you next. A keyboard-first GitHub client for developers who work with coding agents."`, alpha icon uses the `profile` mark in `accent`. | [prd.md](../prd.md) |
| 2026-12-17 | One `<MarkdownEditor>` (CodeMirror 6, live preview) serves every place the user writes Markdown; chosen by ADR-0007's round-trip test, which ProseMirror pipelines failed (6 of 54 and 2 of 54 documents identical). | [0007](0007-documents-as-markdown-in-repo.md#amendments) |
| 2026-12-09 | The 30% rate-limit budget is a target, not a hard blocker; it can be raised by a decision if needed. | [01-read-engine.md](../roadmap/01-read-engine.md) |
| 2026-12-09 | The UI uses npm, and TypeScript stays on 6.0 until `typescript-eslint` supports TypeScript 7. | [AGENTS.md](../../AGENTS.md#commands) |
| 2026-12-09 | The repository is named `kuxyy/pard` and written in English; agents talk to the owner in Brazilian Portuguese keeping technical terms in English. | [AGENTS.md](../../AGENTS.md) |
| 2026-12-09 | The design has its own visual identity; the Figma Community kit is only a reference for structure and measurements. | [design.md](../design.md) |
