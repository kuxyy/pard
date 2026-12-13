# Architecture

How the app is built and the system design rules every piece of code follows. The reason behind each choice is in the [ADRs](adr/README.md). If structure or communication changes, update this file in the same commit.

## Overview

Tauri 2 ([ADR-0002](adr/0002-tauri-with-rust-engine.md)). The Rust engine stores the data, talks to GitHub and makes every decision. The React + TypeScript UI runs in a webview and only renders and captures the keyboard. There is no server ([ADR-0001](adr/0001-github-as-backend.md)).

```mermaid
flowchart LR
    ui["ui (React/TS)\nin-memory store"] -- "typed IPC commands" --> app["app (src-tauri)\nglue, window, keychain"]
    app -- "events: changed{entity, ids}" --> ui
    app --> engine["engine (Rust crate)\nmodel, sync, write queue, db"]
    engine --> cache[("cache.db\ndisposable")]
    engine --> state[("state.db\napp-only")]
    engine -- "trait Github" --> gh["GitHub\nGraphQL + REST"]
```

## Parts

| Part | Does | Never does |
|---|---|---|
| `crates/engine` | Domain model, SQLite, sync engine, write queue, rate-limit budget, GitHub client behind the `Github` trait | Depend on Tauri, on a window or on the UI |
| `src-tauri` (app) | Exposes the engine as IPC commands and events, drives the engine's time with the `advance` loop, keeps the token in the OS keychain, window and global shortcuts | Business rules or SQL |
| `ui` | In-memory store, screens, focus, keyboard, rich editor, themes | Talk to the network, to SQLite or to the file system |
| `scripts/proof` | Proof scripts against the real API | Run as part of the test suite |

## Rules

Each rule says what enforces it. A rule without automatic enforcement is provisional until it gets one.

1. **Dependencies point inward.** `ui` → IPC → `app` → `engine`. The `engine` has no `tauri` in its `Cargo.toml`. Enforced by: an architecture test reading `cargo metadata`.
2. **GitHub sits behind a trait.** `trait Github` with two implementations: the real one and `FakeGithub`, which keeps state in memory and counts the cost of each call. Every engine test uses the fake. Enforced by: the engine doesn't call `reqwest` outside the `github::real` module (architecture test).
3. **One writer per SQLite file.** Each file has a single thread that owns its write connection and receives changes through a channel; reads use connections with `query_only=ON` in WAL mode. No operation depends on an atomic commit across files ([ADR-0008](adr/0008-engine-facade-and-replica.md)). Enforced by: the writer handle type is not `Clone` and doesn't leave the `db` module.
4. **Typed IPC end to end.** Types and commands are generated from Rust to TypeScript (`tauri-specta`). The UI never writes a command name as a string. Enforced by: CI regenerates the types and fails on any diff; ESLint forbids `invoke(` outside the generated file.
5. **The UI reads from memory.** On start, the engine hands the UI the workspace entities; after that it only sends `changed { entity, ids }` events and the UI fetches the ids that changed. No screen waits on the network ([ADR-0006](adr/0006-ui-reads-from-memory.md)). The IPC fixture blocks remote HTTP requests. ESLint flags direct network access in UI code and hardcoded waits in browser tests.
6. **Optimistic writes without re-fetch.** See [ADR-0005](adr/0005-optimistic-writes-without-refetch.md) and [ADR-0008](adr/0008-engine-facade-and-replica.md). Enforced by: an engine test checks that after a confirmed write `FakeGithub` received no read of that object.
7. **Every reader has a budget.** Each periodic read declares its interval and estimated cost; the budget stretches intervals when the target is exceeded and paces writes under the secondary limits. A periodic read is free while nothing changes: it uses a conditional REST read (`If-None-Match`, a free `304`), on its own or as a probe before GraphQL; where GitHub gives no such probe, one GraphQL request across repositories; and only when neither exists, a read per repository whose limitation is proven in [api-proof.md](api-proof.md). See [ADR-0004](adr/0004-rate-limit-budget.md) and the [idle cost of each Reader](#reader-idle-cost). Enforced by: a simulated-day test with `FakeGithub` under 30% of each rate limit, and an idle-reader test (`crates/engine/tests/idle_reader_budget.rs`) where every call that spends while nothing changes must be allowlisted with its reason and its most per read.
8. **Cache and local state are separate.** What comes from GitHub goes to `cache.db`; what only the app knows goes to `state.db`. See [ADR-0003](adr/0003-sqlite-cache-and-local-state.md). Enforced by: a test deletes `cache.db`, syncs with the fake and checks that local state is intact.
9. **Clock and ids are injected.** Nothing reads the system time or generates an id outside `Clock` and `IdGenerator`. Enforced by: clippy `disallowed-methods` for `SystemTime::now`, `Utc::now` and `Uuid::new_v4` outside those modules.
10. **Typed errors.** The engine returns an error `enum` per module (`thiserror`); the UI receives a code and a message. No `unwrap` or `expect` outside tests. Enforced by: clippy `unwrap_used` and `expect_used` as errors.
11. **Colors and fonts are tokens.** The UI uses only semantic tokens ([design.md](design.md)). Enforced by: ESLint forbids literal colors outside the tokens file; a test checks every theme for missing tokens and WCAG AA contrast.
12. **Lint with no discount.** `cargo clippy -- -D warnings`, `cargo fmt --check`, ESLint with `--max-warnings 0` and `tsc --noEmit`. An exception goes in place, with the reason written. A new rule is born with a case that violates it and fails.

## Folders

The engine is split by capability ([ADR-0008](adr/0008-engine-facade-and-replica.md)).

```text
crates/engine/src/
  lib.rs       facade: Engine, Action, Event, Snapshot, Fetch
  model/       domain types (Issue, ProjectItem, PullRequest, Run, Document...)
  replica/     cache.db schema and SQL, write queue, overlay, conflicts, FTS5
  sync/        Scheduler, Budget, Readers
  send/        Sender: Mutation -> GitHub call -> settle
  github/      trait Github; real (reqwest, graphql_client) and fake
  local/       the rest of state.db: preferences, snooze, drafts, themes
  mapping.rs   which Project fields play status, priority and cycle (ADR-0011 decision 3)
  db/          connection setup, one writer thread per file, migrations
src-tauri/     commands, events, token keychain, window
ui/src/
  ipc/         generated by tauri-specta (do not edit)
  store/       in-memory entities and event subscription
  screens/     one folder per PRD screen
  components/  shared pieces (follow docs/design.md)
  themes/      semantic tokens and built-in themes (JSON)
  icons/       SVG icons (see docs/design.md#icons)
  keys.ts      every key binding in one place
scripts/proof/ proofs against the real API
```

## Data model

Two SQLite files per account.

**`cache.db`** (disposable, rebuilt from GitHub):

- `repository`, `project`, `project_field` (the Project's own fields, with single-select options and iterations in the Project's order)
- `issue` (with GitHub's `node_id`, number, title, body, state, dates)
- `project_item` and `field_value` (Project field values per issue)
- `label`, `issue_label`, `milestone`, `user`, `issue_assignee`
- `comment`
- `sub_issue` and `dependency`
- `linked_pr`, `pull_request`, `review`, `requested_reviewer`, `pr_file`
- `check` (check runs and statuses of each open PR's head commit)
- `workflow`, `run`, `job` (with the tail of the failed step's log)
- `release`, `tag`
- `notification` (thread, reason, read)
- `document` (path, blob `sha`, content)
- `sync_cursor` (per reader: last read, ETag or `Last-Modified`)
- `rate_usage` (per clock hour and per limit, `core` or `graphql`: what the app spent, and the latest `x-ratelimit-*` reading for the whole account: limit, remaining, used, reset)

Full-text search with FTS5 over titles, bodies, comments and documents.

**`state.db`** (app-only, never deleted by sync):

- `write_queue` (pending mutations with their state, priority, attempts, error and the base value of each field they change; [ADR-0008](adr/0008-engine-facade-and-replica.md))
- `notification_state` (snoozed until, muted)
- `draft` (text being edited for an issue, comment or document, with the source `sha`)
- `source` (chosen repositories and Projects, with each Project's title)
- `project_mapping` (per Project, which fields play status, priority and cycle; [ADR-0011](adr/0011-project-is-the-home-of-the-workflow.md), decision 3)
- `preference` (intervals, saved views, active theme, fonts, priority icon style)
- `theme` (themes created or imported by the user)

## Sync

**Initial read.** The first read of each scope (a repository's issues and links, a Project's items) is the same Reader with no cursor: it pages through everything and saves its cursor in `cache.db` only at the end, so a scope with a cursor was fully read once (links save an empty one). While some scope was never fully read, the Scheduler tells the listener set with `Engine::on_initial_read` each scope's phase (waiting, reading, done) and the pages and items read so far, at the start of `advance`, after each page and when a read ends. The page total comes from the issues' `Link: rel="last"`, or once the last page arrives; no call is added for it.

**Incremental read.** Each reader has a short interval while the window is focused and a long one otherwise, and the budget may stretch any of them ([ADR-0004](adr/0004-rate-limit-budget.md)):

- Issues: REST list with `since` and ETag. Covers title, body, state, labels and assignees. Pull requests come in the same list and are left out, but they still move `since`.
- Issues and comments page by number over a list sorted by `updated_at`, so they share three rules (`sync::Listing`):
  - `since` moves to the newest `updated_at` listed, pull requests included. It is inclusive, so the newest item comes back once more, with no event.
  - An item edited during a read, on a page already read, moves to the end of the list and the rest shift back by one: the item that opened the next page lands on the page already read and this read misses it. The edited item is then listed twice, so `since` stays at the newest `updated_at` of the page it was first on; the missed item is newer than that page, and the next read gets it. With no edit during a read this costs nothing. A deletion shifts the list the same way with no trace, so it can still hide an item until a newer change.
  - GitHub's `ETag` covers a page's content only: a full page keeps it when an item lands on a page behind it. So the ETag kept is the last page's, only when that page had room left, `since` did not move and nothing was listed twice. Every change at or after `since` then changes that page, so a `304` on it says nothing changed; a `200` starts the read over from page 1. `since` not moving means an earlier read, at least one interval before, already listed everything in that second, so nothing more can be written in it. The cursor keeps the page number (`read_cursor.etag_page`). When 100 items or more share the newest second (after pull requests or a bulk edit), `since` cannot move past them until a newer change: the reads cost nothing while the last page has room, and the whole list, one request per 100 items, when the count is an exact multiple of 100.
- Comments: one REST list per chosen repository (`/repos/{owner}/{repo}/issues/comments`, oldest update first) with `since` and ETag, on the issues' intervals. One request per 100 comments on the first read, then one per read while comments move and a free `304` when nothing did. A list per issue would cost one request per issue on every read, and could not tell which issues to read again: editing a comment does not move its issue's `updated_at`. Comments on pull requests come in the same list and are left out (their `html_url` has `/pull/`), but they still move `since`; `since` and the `ETag` follow the rules above. Known gaps: a deleted comment never shows up in the list, so it stays in the cache until the cache is rebuilt; and the comments of a Project item's issue whose repository is not chosen are not read.
- Project items: REST with `q=updated:>=<day of last read>` and `ETag`, dropping items whose `updated_at` is older than the last read. Covers status, priority, cycle and the other fields. The same read brings the Project's title and field layout, and each item's issue, whatever its repository. An unchanged Project answers `304`, which is free. The `ETag` is sent only when the last read fit in one page with room left, since a full page keeps its `ETag` when an item lands on a new page behind it. Otherwise (the first read, or one that spanned pages, as after adding hundreds of items today: the day filter then brings them all back on every read) the read starts with a probe of the Project itself, REST `GET …/projectsV2/{n}` with `If-None-Match`: its `ETag` follows the Project's `updated_at`, which every item added, removed or changed and every edit, close or reopen of an item's issue moves ([API proof](api-proof.md#project-probe)). Its free `304` ends the read, so a Project of any size costs nothing while unchanged, and one request plus its pages when it changed. The probe's `ETag` is the one taken before the pages and is kept only when this read made it, so a change during a read is seen by the next one. A Project that grows past one page in a read that kept the page `ETag` has no probe yet, so the next read reads it once more.
- Links (sub-issues and dependencies): re-read for open issues on a long interval, because no date changes when they change.
- PRs: REST `ETag` probe (`GET /repos/{owner}/{repo}/pulls?state=all&sort=updated&direction=desc&per_page=1` with `If-None-Match`, free `304` when unchanged) before GraphQL ordered by descending `UPDATED_AT`, with review summaries and a light `statusCheckRollup { state }`. Read details on demand.
- Checks: one batched GraphQL `nodes(ids:)` read across all chosen repositories (up to 50 PRs per point) for the open PRs that matter (yours, your agents', or on screen), on a short interval.
- Actions: list of runs per repository with ETag; runs in progress are re-read until they finish.
- Releases: list per repository with ETag, on a long interval.
- Notifications: list with `If-None-Match` and the stored ETag, honoring `X-Poll-Interval` on both 200 and 304 ([API proof](api-proof.md#part-2)).
- Inbox alerts: no read of their own. At the end of each `advance`, `inbox::producers` turns what the PR and Actions Readers wrote into the app's alerts, in one `cache.db` transaction, and adds the rows to the same `Changed`. Each PR fact (`pr_fact`) is used once (`inbox_fact_seen`): an agent's new PR, a review requested from the viewer, a review on the viewer's PR. A changed open PR of the viewer or an agent samples its head's checks rollup: failing raises one check alert per head and episode, enriched with the failed check, its step and its Actions job; passing, a new head, a merge or a close retires it. An active failed or stuck run transition raises a run alert that targets its attempt; a stuck run that moves on, or a later attempt that succeeds, retires it. The viewer comes from `state.db` and wins over everything; agents are the logins the PR screen names plus any author GitHub flags as a bot (`author_is_bot` in `cache.db`), so bots' PRs and head checks are watched from the first sync and after a restart. Nothing is consumed before the viewer is known, and a fact that waits on its author (an open PR's opening, a failed check on its current head) stays pending until it is decided: an agent named later gets the alerts of its still-open PRs once, and a close or a moved head in the meantime decides it with no alert.
- Documents: tree of the chosen folder with ETag; only blobs whose `sha` changed are downloaded.

See [API proof, part 1](api-proof.md#part-1) for issue and Project reads and [part 2](api-proof.md#part-2) for the later Readers and remaining write cases.

### Reader idle cost

What each Reader spends while nothing changes on GitHub, audited in the code on 2026-12-13 (issue #30) and measured by `crates/engine/tests/idle_reader_budget.rs` over 10 repositories, a Project, an agent's open PR in each repository and one run stuck in progress. "Free" means both `RealGithub` and `FakeGithub` send `If-None-Match` and turn a `304` into zero spend. Costs are per hour, focused / background.

| Reader | Idle read | Free | Idle cost per hour | Why it spends, and the next step |
|---|---|---|---|---|
| Issues | REST list with `since` and the last page's `ETag` | Yes | 0 / 0 | |
| Comments | REST list per repository with `since` and `ETag` | Yes | 0 / 0 | |
| Project items | Items page `ETag` (or Project probe when spanning pages), plus `/fields` `ETag` probe every 10 / 60 min | Items & fields yes, workflows fallback no | 1 / 0 GraphQL points per Project | Field and option edits move `/projectsV2/{n}/fields` (free `304` when idle); workflow edits move neither `ETag` ([API proof, Issue #31](api-proof.md#idle-probe-proofs-issue-31)), so a slow GraphQL fallback runs every 60 min focused / 6 h background. |
| Links | Aliased cross-repository GraphQL (`list_issue_links_batch`), right-sized to cached open issues; skipped when a repository has 0 open issues | No | 24 / 4 GraphQL points (10 × 20 open issues; `ceil(sum(first)/50)` per batch, 0 without open issues) | Linking moves no date ([API proof, part 1](api-proof.md#part-1)) and does not appear in `/issues/events` ([Issue #31](api-proof.md#idle-probe-proofs-issue-31)); right-sized aliasing cuts cost by 5×+. |
| Notifications | REST page 1 `ETag`, `X-Poll-Interval` honored | Yes | 0 / 0 | |
| Releases, tags, milestones | Per-page REST `ETag`s (`1..=N`) kept whenever the last page has `< 100` items | Yes (except exact multiples of 100) | 0 / 0 | All pages answer free `304` on idle without probing out-of-bounds pages (`/releases` returns `422`, [Issue #31](api-proof.md#idle-probe-proofs-issue-31)); exact multiples of 100 drop `ETag`s so a trailing item is never hidden. |
| Workflows | REST page 1 `ETag`, kept only when the list fits one page | Up to 100 workflows | 0 / 0 | A list over 100 workflows reads every page at every read. |
| Runs | REST `ETag` on all runs, `in_progress`, `queued`, and per-attempt `list_run_jobs` (page 1 when jobs fit on one page) | Yes | 0 / 0 | Stuck runs' job polls answer free `304` while steps do not progress ([Issue #31](api-proof.md#idle-probe-proofs-issue-31)). |
| PRs | REST `/pulls?state=all&sort=updated&direction=desc&per_page=1` `ETag` probe before GraphQL list | Yes | 0 / 0 | Free `304` when no PR changed (issue #29; [proven](api-proof.md#part-2)). |
| Checks | GraphQL `nodes(ids:)` of watched open PRs across all chosen repositories (up to 50 PRs per point) | No | 72 / 6 GraphQL points | A check's completion moves neither `updatedAt` nor `/events` ([API proof, part 2](api-proof.md#part-2)); batched across repositories (issue #28). |
| Documents (milestone 11) | Planned: the docs subtree with `ETag`, changed blobs 20 per GraphQL point | Planned | 0 / 0 | Not built yet; must join the idle-reader test when it is. |

Measured idle total: **0 REST requests** and **97 GraphQL points** an hour focused (72 checks + 24 links + 1 Project workflow fallback), **0 REST** and **10 GraphQL points** in the background (down from 12 REST / 1,146 GraphQL focused before #28–#31). Whether a free `304` counts toward GitHub's per-minute secondary limit is not proven, and the Budget does not count it: focused over 10 repositories the idle Readers make about 145 REST requests a minute (83 of them the Runs Reader's three per repository, 5 from the PR probe), under GitHub's 900 even if every one counts.

**PR checks and Actions share one job lookup and one retry.** A PR check knows its run and job but not the attempt; GitHub gives each attempt's jobs new IDs, so the job names its attempt and `M7ActionsBridge::lookup_job` finds it in the Actions cache. A PR's "retry failed jobs" goes through the Actions rules first (`actions::send::validate_check_retry`): it is refused while the run is running again or when the check failed on an older attempt than the run's current one, and a run gets one retry in the write queue, whichever screen asked first.

**Writes.** See [ADR-0005](adr/0005-optimistic-writes-without-refetch.md) and [ADR-0008](adr/0008-engine-facade-and-replica.md). Documents are sent with `createCommitOnBranch` ([ADR-0007](adr/0007-documents-as-markdown-in-repo.md)).

**Conflicts.** Last write wins per field. If GitHub's value differs from the base value saved in the write queue, GitHub's value wins and the app says so. The base is the value shown when the change was made, so a change made on top of an earlier one still in the queue has that one's target as its base. If GitHub refuses the earlier change, every later change to the same field built on it takes the refused change's base, in the same transaction: it is then compared with what GitHub held before the chain, never with a value GitHub did not have, and the item shows GitHub's own reason. Once a later change to the field is confirmed, the earlier refusal leaves the queue. (Recording GitHub's value before the overlay as the base would make the second change of a chain look like a conflict as soon as the first one is confirmed; merging a pending change into the one before it cannot cover a change already being sent.) A document in conflict (its `sha` changed since the draft) is never overwritten: the app shows both versions.

## How the code is today

What is implemented through milestone 5 (details live in module docstrings and tests):

- **`src-tauri` (`pard`):** Opens `Engine` in the app data directory with `RealGithub` and the OS keychain token (`keyring`). Exposes typed commands and events via `tauri-specta` (`ui/src/ipc/bindings.ts`) covering auth (OAuth device flow + refresh), sources and Project mapping/settings, `snapshot` / `fetch`, issue/comment/Project writes, and UI preferences. Drives `Engine::advance` in a loop woken by focus changes, actions, sign-in, or `next_wake`.
- **`crates/engine` — core & storage:**
  - `db`: one non-`Clone` writer thread per SQLite file, `query_only` readers, WAL + PRAGMAs, `cache.db` rebuild on schema change, versioned `state.db` migrations, FTS5 tokenizer.
  - `model` & `mapping`: domain types (`Issue`, `Comment`, `ProjectItem`, `Project`, `ProjectMapping`, `ProjectInfo`) and automatic per-Project field detection for status, priority, cycle and estimate ([ADR-0011](adr/0011-project-is-the-home-of-the-workflow.md)).
  - `replica`: `cache.db` upserts (`WHERE excluded.updated_at > updated_at RETURNING`), `read_cursor`, `write_queue` with `User` / `Background` priority, crash-safe 3-step confirmation, recovery on open and before sends, and in-memory overlays for items, issues, Projects and comments ([ADR-0005](adr/0005-optimistic-writes-without-refetch.md), [ADR-0008](adr/0008-engine-facade-and-replica.md)).
  - `fonts` enumerates installed OpenType and TrueType families from standard platform directories on a blocking worker. The window uses bundled Geist while loading preferences.
  - `local`: `state.db` tables for sources, project mappings, drafts (comment boxes), preferences and themes.
- **`crates/engine` — sync & writes:**
  - `sync`: `Scheduler`, `Budget` (primary 30% target + secondary limits + `x-ratelimit-*` headers, [ADR-0004](adr/0004-rate-limit-budget.md)), and Readers for `issues`, `comments`, `project_items` (with free Project probe when spanning pages) and `links`, plus the simulated-day test.
  - `send`: drains the write queue before Readers, batching up to 20 compatible Project item or issue label/assignee mutations into one aliased GraphQL request. Covers issue field edits, issue edit/close/reopen/create chains, comment post/edit/delete, and Project creation/field additions, with conflict detection, retry/backoff, and exact-text lookup for `unknown` creates/posts.
  - `auto_add`: queues missing open issues of linked, chosen, read repositories as background writes, settles queued adds immediately when a read brings the item, and follows the single-source initial status rule ([ADR-0011](adr/0011-project-is-the-home-of-the-workflow.md)).
  - `github`: `trait Github` with `RealGithub` (OAuth device flow, REST + GraphQL, `NoAnswer` classification, rate-limit header tracking) and `FakeGithub` (in-memory deterministic test double with cost accounting).
- **`ui` (React 19, TypeScript 6.0, Vite):**
  - `store/`: pure in-memory store (`loadStore`, `applyFetched`, selectors), serialized fetch queue, and optimistic previews (`edit`) protected against older in-flight fetches ([ADR-0006](adr/0006-ui-reads-from-memory.md)).
  - `screens/`: Sign-in, Sources picker (with Project creation, field mapping menus, auto-add and initial-status controls), virtualized list and board sharing filters and selection, command palette, Appearance, Issue Detail (safe GFM Markdown, inline edit, close/reopen, comments with drafts and `R`), and New Issue dialog (including reopening refused creates).
  - Bulk edits apply one optimistic store update. The engine resolves label names and logins to repository-specific IDs. The UI starts with cached values and requests more options through `repo_issue_options`. Label and assignee cursors advance independently, up to ten pages.
  - `themes/` & `icons/`: five built-in themes (Ayu Dark default) validated for WCAG AA contrast, custom theme import and editing, independent UI and mono fonts, custom status and priority icons.
  - `e2e/`: Playwright suite against Vite with mocked Tauri IPC (`ui/e2e/tauri-mock.ts`).
- **`scripts/proof/`:** Manual proofs run against the real GitHub API (never part of the test suite): sign-in, read issues/comments/Project probe, issue/comment/Project writes, auto-add, and database-matches-site check.
