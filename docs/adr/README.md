# Decisions

All project decisions live here. An unanswered question goes to the [roadmap](../roadmap/README.md#open-questions) or to an issue with the `decision` label.

**How to maintain**

- **One ADR per topic.** An architecture decision, or one that changes a PRD principle, becomes an ADR (`NNNN-title.md`, sequential numbering) with Context, Decision, Alternatives considered and Consequences.
- **Edit in place, log in `## Amendments`.** When an accepted decision is adjusted later, update the ADR directly so its `## Decision` always reflects the current truth, and add a dated bullet to the `## Amendments` appendix at the bottom of that ADR. Do not create a new ADR just to patch an existing one; full history lives in git.
- **Decision log for small, standing decisions only.** A smaller decision (a UI rule, a tool, a process) becomes one concise row (at most two sentences) in the **Decision log**, with date and where the detail lives. Remove or update rows when superseded; the log is not a changelog (code changes go in commits).
- Every new ADR also goes into the **Index**.

## ADR index

| ADR | Status | Last amended |
|---|---|---|
| [ADR-0001: GitHub is the whole backend](0001-github-as-backend.md) | Accepted (2026-12-08) | — |
| [ADR-0002: Tauri 2 with a Rust engine and a React UI](0002-tauri-with-rust-engine.md) | Accepted (2026-12-08) | 2026-12-09 |
| [ADR-0003: SQLite in two files: a disposable cache and local state](0003-sqlite-cache-and-local-state.md) | Accepted (2026-12-08) | 2026-12-09 |
| [ADR-0004: GitHub's rate limit is a budget with a 30% target and secondary-limit pacing](0004-rate-limit-budget.md) | Accepted (2026-12-08) | 2026-12-10 |
| [ADR-0005: Optimistic writes, write queue, and no re-fetch after confirmation](0005-optimistic-writes-without-refetch.md) | Accepted (2026-12-08) | 2026-12-11 |
| [ADR-0006: The UI reads from an in-memory store, patched by engine events](0006-ui-reads-from-memory.md) | Accepted (2026-12-08) | 2026-12-10 |
| [ADR-0007: Documents are Markdown files in the repository, edited in a rich editor](0007-documents-as-markdown-in-repo.md) | Accepted (2026-12-09) | 2026-12-09 |
| [ADR-0008: A passive engine behind a small facade, and a Replica that overlays pending mutations](0008-engine-facade-and-replica.md) | Accepted (2026-12-09) | 2026-12-12 |
| [ADR-0009: Our own visual identity, with generated themes, design tokens and user-chosen fonts](0009-visual-identity-and-themes.md) | Accepted (2026-12-09) | 2026-12-14 |
| [ADR-0010: Open source under AGPL-3.0-only](0010-open-source-agpl.md) | Accepted (2026-12-09) | 2026-12-12 |
| [ADR-0011: The Project is the home of the workflow and the scope of navigation, and pard adds open issues to it](0011-project-is-the-home-of-the-workflow.md) | Accepted (2026-12-10) | 2026-12-15 |
| [ADR-0012: The issue carries its own planning, and a pard project only groups issues](0012-issue-carries-its-own-planning.md) | Proposed (2026-12-16); would replace ADR-0011 | — |

## Decision log

| Date | Decision | Detail |
|---|---|---|
| 2026-12-16 | Inside a Project, `S` and `P` act on that Project's item of the issue. This supersedes the 2026-12-11 "first chosen Project" rule, which now applies to All issues only. | [ADR-0011](0011-project-is-the-home-of-the-workflow.md#consequences) |
| 2026-12-12 | Project items reads that cannot keep a single-page `ETag` start with a free REST probe (`GET …/projectsV2/{n}` with `If-None-Match`), keeping its `ETag` in its own `read_cursor` row. | [api-proof.md](../api-proof.md#project-probe) |
| 2026-12-11 | Refused issue creates persist across restarts until retried (`Enter` reopens the form) or discarded (`Delete` with confirmation); other refusals clear on the next start. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-11 | Keyboard shortcuts in detail/list: `E` edits title/body (each changed text is its own write), `Shift+C` closes/reopens (reading the Shift key, never Caps Lock), `R` focuses the comment box (draft saved in `state.db`), `Ctrl/Cmd+Enter` submits. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-11 | In All issues, `S` and `P` act on the issue's item in the first chosen Project (in source order) that holds it; the UI shows an optimistic preview before `changed` arrives and protects it against older in-flight fetches. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-11 | Issues and comments Readers advance `since` with pull requests too, keep only the last page's `ETag` when it has room left and `since` did not move, and hold `since` when an edit shifts an item mid-read. | [architecture.md](../architecture.md#sync) |
| 2026-12-10 | Read-only issue details render Markdown with `react-markdown`, `remark-gfm`, `rehype-raw` and `rehype-sanitize`'s default schema (GitHub's safe HTML subset); links do not navigate the webview. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-10 | Navigation keys: `G I` opens the issue list, `G S` opens Sources (1 s chord timeout, ignored while typing); in detail, `Esc` returns preserving focus/filters/scroll and `J`/`K` step through issues. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-10 | Priority icon style (`lines` or `bars`) is stored in `state.db`'s `preference` table under `priority_icons` (default `lines`). | [design.md](../design.md#approved-2026-12-10) |
| 2026-12-10 | Project items are read with REST + `ETag` instead of GraphQL so an unchanged Project costs 0 points instead of 144 points per focused hour; each item's issue is also upserted even if its repository is not chosen. | [architecture.md](../architecture.md#sync) |
| 2026-12-10 | Brand copy and icon: app named `pard`, header `"less noise. more progress."`, subheader `"Plan your work. See what needs you next. A keyboard-first GitHub client for developers who work with coding agents."`, alpha icon uses the `profile` mark in `accent`. | [prd.md](../prd.md) |
| 2026-12-09 | The 30% rate-limit budget is a target, not a hard blocker; it can be raised by a decision if needed. | [01-read-engine.md](../roadmap/01-read-engine.md) |
| 2026-12-09 | The UI uses npm, and TypeScript stays on 6.0 until `typescript-eslint` supports TypeScript 7. | [AGENTS.md](../../AGENTS.md#commands) |
| 2026-12-09 | The repository is named `kuxyy/pard` and written in English; agents talk to the owner in Brazilian Portuguese keeping technical terms in English. | [AGENTS.md](../../AGENTS.md) |
| 2026-12-09 | The design has its own visual identity; the Figma Community kit is only a reference for structure and measurements. | [design.md](../design.md) |
| 2026-12-14 | A custom theme keeps the theme generator's inputs (base, accent, contrast) next to its colors. The UI computes the colors and the engine only stores both; editing a color by hand drops the inputs. | [design.md](../design.md#themes) |
| 2026-12-14 | Issue and pull request rows open one generic context menu (right click, `Shift+F10` or the menu key) whose entries are pure functions per row kind; its actions are the same writes as the keyboard's, plus open on GitHub and copy. | [design.md](../design.md#component-measurements) |
| 2026-12-12 | A Project filter scopes workflow edits across the list, board and detail. Bulk changes match option names first and use semantic mappings only when unique. | [PRD](../prd.md#keyboard) |
| 2026-12-12 | M7 owns shared check and job references. M8 consumes engine transitions for local alerts. M9 and M10 supply their own transitions without adding Inbox polls. | [Implementation contracts](../roadmap/README.md#implementation-contracts-for-milestones-710) |
| 2026-12-16 | Sources explains auto-add in one line per setting, inside a Project's settings that fold, instead of a fixed paragraph; longer reasons go to tooltips. | [design.md](../design.md#component-measurements) |
