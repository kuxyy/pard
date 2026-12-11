# Decisions

All project decisions live here. An unanswered question goes to the [roadmap](../roadmap/README.md#open-questions) or to an issue with the `decision` label.

**How to maintain**

- An architecture decision, or one that changes a PRD principle, becomes a new ADR (`NNNN-title.md`, sequential numbering) with Context, Decision, Alternatives considered and Consequences.
- Never rewrite an accepted ADR. Write a new one that supersedes it and mark the old one "Superseded by ADR-XXXX".
- A smaller decision (a UI rule, a tool, a process) becomes one line in the **Decision log**, with the date, the decision in at most two sentences and where the detail lives. The log is not a changelog: what changed in the code goes in the commit.
- Every new ADR also goes into the **Index**.

## ADR index

| ADR | Status |
|---|---|
| [ADR-0001: GitHub is the whole backend](0001-github-as-backend.md) | Accepted (2026-12-08) |
| [ADR-0002: Tauri 2 with a Rust engine and a React UI](0002-tauri-with-rust-engine.md) | Accepted (2026-12-08) |
| [ADR-0003: SQLite in two files: a disposable cache and local state](0003-sqlite-cache-and-local-state.md) | Accepted (2026-12-08), amended by ADR-0008 |
| [ADR-0004: GitHub's rate limit is a budget with a 30% target](0004-rate-limit-budget.md) | Accepted (2026-12-08), partially superseded by ADR-0011 |
| [ADR-0005: Optimistic writes, with no re-fetch after confirmation](0005-optimistic-writes-without-refetch.md) | Accepted (2026-12-08), partially superseded by ADR-0008 and ADR-0015 |
| [ADR-0006: The UI reads from an in-memory store, patched by engine events](0006-ui-reads-from-memory.md) | Accepted (2026-12-08) |
| [ADR-0007: Documents are Markdown files in the repository, edited in a rich editor](0007-documents-as-markdown-in-repo.md) | Accepted (2026-12-09), partially superseded by ADR-0012 |
| [ADR-0008: A passive engine behind a small facade, and a Replica that overlays pending mutations](0008-engine-facade-and-replica.md) | Accepted (2026-12-09) |
| [ADR-0009: Our own visual identity, with themes, user-chosen fonts and the Geist typeface](0009-visual-identity-and-themes.md) | Accepted (2026-12-09) |
| [ADR-0010: Open source under MIT or Apache-2.0, at the user's option](0010-open-source-mit-apache.md) | Accepted (2026-12-09) |
| [ADR-0011: The rate-limit budget also covers GitHub's secondary limits](0011-budget-covers-secondary-limits.md) | Accepted (2026-12-09) |
| [ADR-0012: Documents are sent with `createCommitOnBranch`](0012-documents-sent-with-create-commit-on-branch.md) | Accepted (2026-12-09) |
| [ADR-0013: The Project is the home of the workflow, and pard adds new issues to it](0013-project-is-the-home-of-the-workflow.md) | Accepted (2026-12-10) |
| [ADR-0015: A confirmed write does not move a Reader's cursor](0015-confirmed-write-keeps-reader-cursor.md) | Accepted (2026-12-11) |

## Decision log

| Date | Decision | Detail |
|---|---|---|
| 2026-12-11 | A change queued on top of an earlier change to the same field takes that change's base if GitHub refuses it, so it is compared with what GitHub held before and never fails with an invented conflict; a confirmed change drops older refusals of its field. Chosen over recording GitHub's value before the overlay as the base (the second change of a chain would look like a conflict once the first is confirmed) and over merging pending changes (cannot cover one already being sent). | [architecture.md](../architecture.md#sync) |
| 2026-12-11 | An item with unsettled changes shows the error of the oldest one whose send failed, rate limits included, even with later changes queued behind it. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-11 | Every send starts by finishing what a database error left halfway in this run (`confirmed` finished, `sending` sent again in its place), as `recover` does on open but keeping refusals; after such an error the Sender runs again in 2 s. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-11 | The Sender reads the rate-limit headers after each write, so a write that empties the GraphQL limit holds the next; a GraphQL `RATE_LIMITED` error waits for `retry-after` or the reset in its headers instead of a fixed minute. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-11 | Factual correction to ADR-0015 (no change to the decision): the periodic read after a write answers `200`, one REST request, instead of a free `304`, because the write changed the object's `ETag`; no request is added for the write. | [ADR-0015](0015-confirmed-write-keeps-reader-cursor.md) |
| 2026-12-11 | The UI keeps the user's own change over every store answer asked before the engine holds it, so a read already on the way never flickers it back; `set_issue_field` says whether it queued anything, and when it did not the UI fetches the item again instead of waiting for a `changed` that never comes. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-11 | A create (issue or comment) whose answer never arrived is `unknown`, never resent blindly: before resending, the Sender looks it up by exact text (by the user, on the same target, created after the send, with the identical title or body). No marker goes into bodies; two identical creates sent seconds apart may be taken as one. Owner's choice over an invisible `<!-- pard:… -->` marker. | [api-proof.md](../api-proof.md#issue-writes) |
| 2026-12-11 | `S` and `P` act on the issue's item in the first chosen Project, in source order, that holds it: the one whose status and priority the list and the detail show (ADR-0013). An issue in no chosen Project, or a Project with no such field, gets a short note where the menu would open. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-11 | The UI puts the user's own status or priority change in its store before the engine's `changed` arrives, so the new value shows within one render; the engine's copy then replaces it, and a refused command fetches the item again. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-11 | A change GitHub refused, or that GitHub's own newer value beat, stays on its item with the reason until the next change to that item or the next start, so the row and the detail can say why the value went back. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-10 | Each chosen Project's field mapping lives in `state.db` (`project_mapping`): detected once on the first read, changed only by the user (`set_project_mapping`), so it survives re-reads and a deleted cache. Fields, options and iterations go to `cache.db` (v7) from the query that already finds the Project, so detection costs no extra call, even on a `304`. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-10 | Status is the built-in `Status` field and cycle the first iteration field; priority is a single select named so in several languages, else one whose options name priorities. Priority levels fall back to option order (top is most urgent) and an unknown status name means todo. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-10 | A discreet line under each chosen Project in the sources picker names its status, priority and cycle fields, each changed from a keyboard menu with `None`. A missing one reads "not found" and never blocks Save. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-10 | The list and detail read status, priority and cycle through the mapping of the first chosen Project that holds the issue, and the list filters by cycle. This replaces matching fields by name and having no cycle filter. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-10 | List groups follow the chosen Projects' Status option order, then unlisted statuses, "No status" and "Closed". This replaces the fixed order of usual names, which now only orders the unlisted ones. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-10 | Labels keep their GitHub color and issues their assignees, both from the answers already read. The UI shows a color dot per label and up to 3 avatars per row, with the login's initial when there is no picture. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-10 | A Project's items bring their issues, so issues from repositories not chosen show up too, applied by the same newer-only upsert and at no extra call. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-10 | A chosen Project's title is kept in `state.db` (`source.title`), from the picker or learned on the first read, and names its scope and detail section. This replaces "Project 1", "Project 2". | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-10 | The read-only issue detail renders Markdown with `react-markdown` and `remark-gfm` (tables, task lists, code): raw HTML is limited to GitHub's safe subset (`rehype-raw` and `rehype-sanitize`'s default schema), so scripts, styles and event handlers never run, and links do not navigate the window until an engine command opens them in the browser. The rich editor for descriptions, comments and documents is still open question 6. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-10 | `G` followed by a letter jumps between screens: `G I` to the issue list (closing the detail, or leaving the sources picker without saving), `G S` to the sources picker. A `G` waits 1 s for its letter, and never fires while typing in a field. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-10 | In the issue detail, `Esc` goes back to the list with its focus, filters and scroll, and `J`/`K` open the next or previous issue in the list's order; the arrows scroll the description. The snapshot has no Project names, so with several chosen Projects the side panel names them "Project 1", "Project 2" in source order. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-10 | The priority icon style (lines or bars) is the first UI preference: a typed `PriorityIcons` on the engine facade, stored in `state.db`'s `preference` table under `priority_icons`, read once on start and changed from the list's Display menu; an unknown value falls back to lines. | [design.md](../design.md#approved-2026-12-10) |
| 2026-12-10 | In the issue list, an issue in several chosen Projects takes its Status and Priority from the first of them in source order; the fields are matched by the names `Status` and `Priority`, ignoring case. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-10 | The issue list puts issues without a Project status under "No status" when open and "Closed" when closed, after every status; empty groups are hidden. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-10 | The cache keeps each item's value but not the order of the Project's Status options, so list groups follow a fixed order of the usual names (Backlog, Todo, In progress, In review, Done, Canceled), then other statuses by name; inside a group, the most recently updated issue first. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-10 | The issue list has no cycle filter yet: the cache stores an iteration's title under the field's name but not the field's type, so the UI cannot tell which field is the cycle. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-10 | Issue bodies go in the UI's snapshot: 2,000 issues with 1 KB bodies are 2.6 MB of JSON, read and serialized in about 20 ms, so the detail opens without a call. The snapshot and `fetch` cover only the chosen sources, and a `fetch` that leaves an id out tells the store to drop it. A `Links` change is fetched as issues, which carry their links. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-10 | The initial read is tracked per scope (issues, Project items, links), not per source, and reaches the UI as its own event, `InitialReadProgress`, sent during `advance`; `SyncStatus` keeps reporting one `advance`'s spend. A scope counts as read once its cursor is saved; the progress costs no call. | [architecture.md](../architecture.md#sync) |
| 2026-12-10 | The Budget also reads the `x-ratelimit-*` headers, which count the agents too: with less than 30% of a limit left for the account it stretches intervals in proportion, and with nothing left the work on that limit waits for the reset. Reads stay under half of each per-minute secondary limit, counting GraphQL in hourly points. A secondary limit with no `retry-after` and no reset to come waits a minute, as GitHub asks. | [architecture.md](../architecture.md#how-the-code-is-today) |
| 2026-12-10 | The subheader is "Plan your work. See what needs you next. A keyboard-first GitHub client for developers who work with coding agents." The alpha logo and app icon use the `profile` mark in the `accent` color, in `assets/brand/`. | [prd.md](../prd.md) |
| 2026-12-10 | Project items are read with the REST API and `ETag` instead of GraphQL: an unchanged Project costs nothing instead of 144 points per focused hour. | [architecture.md](../architecture.md#sync) |
| 2026-12-09 | The 30% per rate limit is a target, not a blocker; it is raised by a decision if the app needs more. Its test arrives in milestone 1, and the no re-fetch test in milestone 3. | [01-read-engine.md](../roadmap/01-read-engine.md) |
| 2026-12-09 | The UI uses npm, and TypeScript stays on 6.0 until `typescript-eslint` supports TypeScript 7. | [AGENTS.md](../../AGENTS.md#commands) |
| 2026-12-09 | The repository is renamed to `kuxyy/pard`; GitHub redirects the old URL. | [prd.md](../prd.md) |
| 2026-12-09 | The app is named `pard` for now, with the header "less noise. more progress."; the repository keeps its name. | [prd.md](../prd.md) |
| 2026-12-09 | The repository is in English; agents talk to the owner in Portuguese with technical terms in English. | [AGENTS.md](../../AGENTS.md) |
| 2026-12-09 | The design has its own identity; the Figma Community kit is only a reference for structure and measurements. | [design.md](../design.md) |
| 2026-12-08 | The scope becomes a PRD and splits into `prd.md`, `roadmap/`, `architecture.md`, `api-proof.md` and ADRs. | [docs/README.md](../README.md) |
| 2026-12-08 | The scope grows to PRs, Actions, Releases, the inbox and documents (milestones 6 to 11). | [roadmap/](../roadmap/README.md) |
