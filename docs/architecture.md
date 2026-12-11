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
5. **The UI reads from memory.** On start, the engine hands the UI the workspace entities; after that it only sends `changed { entity, ids }` events and the UI fetches the ids that changed. No screen waits on the network ([ADR-0006](adr/0006-ui-reads-from-memory.md)). Enforced by: UI tests with a fake IPC and no network.
6. **Optimistic writes without re-fetch.** See [ADR-0005](adr/0005-optimistic-writes-without-refetch.md) and [ADR-0008](adr/0008-engine-facade-and-replica.md). Enforced by: an engine test checks that after a confirmed write `FakeGithub` received no read of that object.
7. **Every reader has a budget.** Each periodic read declares its interval and estimated cost; the budget stretches intervals when the target is exceeded and paces writes under the secondary limits. See [ADR-0004](adr/0004-rate-limit-budget.md) and [ADR-0011](adr/0011-budget-covers-secondary-limits.md). Enforced by: a simulated-day test with `FakeGithub` under 30% of each rate limit.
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
  mapping.rs   which Project fields play status, priority and cycle (ADR-0013 decision 3)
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

- `write_queue` (pending mutations with their state, attempts, error and the base value of each field they change; [ADR-0008](adr/0008-engine-facade-and-replica.md))
- `notification_state` (snoozed until, muted)
- `draft` (text being edited for an issue, comment or document, with the source `sha`)
- `source` (chosen repositories and Projects, with each Project's title)
- `project_mapping` (per Project, which fields play status, priority and cycle; [ADR-0013](adr/0013-project-is-the-home-of-the-workflow.md), decision 3)
- `preference` (intervals, saved views, active theme, fonts, priority icon style)
- `theme` (themes created or imported by the user)

## Sync

**Initial read.** The first read of each scope (a repository's issues and links, a Project's items) is the same Reader with no cursor: it pages through everything and saves its cursor in `cache.db` only at the end, so a scope with a cursor was fully read once (links save an empty one). While some scope was never fully read, the Scheduler tells the listener set with `Engine::on_initial_read` each scope's phase (waiting, reading, done) and the pages and items read so far, at the start of `advance`, after each page and when a read ends. The page total comes from the issues' `Link: rel="last"`, or once the last page arrives; no call is added for it.

**Incremental read.** Each reader has a short interval while the window is focused and a long one otherwise, and the budget may stretch any of them ([ADR-0004](adr/0004-rate-limit-budget.md)):

- Issues: REST list with `since` and ETag. Covers title, body, state, labels and comments.
- Project items: REST with `q=updated:>=<day of last read>` and `ETag`, dropping items whose `updated_at` is older than the last read. Covers status, priority, cycle and the other fields. The same read brings the Project's title and field layout, and each item's issue, whatever its repository. An unchanged Project answers `304`, which is free. The `ETag` is sent only when the last read fit in one page with room left, since a full page keeps its `ETag` when an item lands on a new page behind it.
- Links (sub-issues and dependencies): re-read for open issues on a long interval, because no date changes when they change.
- PRs: GraphQL with `updated:>=`, bringing reviews, requested reviewers and the check summary (`statusCheckRollup`).
- Checks: re-read the check summary only for the open PRs that matter (yours, your agents', or on screen), on a short interval.
- Actions: list of runs per repository with ETag; runs in progress are re-read until they finish.
- Releases: list per repository with ETag, on a long interval.
- Notifications: list with `Last-Modified`, honoring the `X-Poll-Interval` GitHub returns.
- Documents: tree of the chosen folder with ETag; only blobs whose `sha` changed are downloaded.

The three issue and Project reads are necessary ([API proof, part 1](api-proof.md#part-1)). The others still need proof ([part 2](api-proof.md#part-2)).

**Writes.** See [ADR-0005](adr/0005-optimistic-writes-without-refetch.md) and [ADR-0008](adr/0008-engine-facade-and-replica.md). Documents are sent with `createCommitOnBranch` ([ADR-0012](adr/0012-documents-sent-with-create-commit-on-branch.md)).

**Conflicts.** Last write wins per field. If GitHub's value differs from the base value saved in the write queue, GitHub's value wins and the app says so. A document in conflict (its `sha` changed since the draft) is never overwritten: the app shows both versions.

## How the code is today

This section describes what actually exists, not the plan.

- Cargo workspace with `crates/engine` and `src-tauri` (package `pard`).
- `src-tauri`: opens the engine in the app data directory on start with the real adapter and the token from the OS keychain (`keyring`; Credential Manager, Keychain or the Secret Service). Commands through `tauri-specta`: `app_info`, `auth_state`, `sign_in` (starts the device flow, copies the code with the clipboard plugin, opens the page with the opener plugin, and waits for the approval in the background), `sign_out`, `sources`, `set_sources`, `available_sources`, `snapshot` and `fetch` (entity and ids; both answer a `SnapshotView` of `IssueView`s, with labels and their colors and assignees, `ProjectItemView`s and `ProjectView`s, with fields, mapping and what each option means), `set_project_mapping` (which emits `changed` for that Project), `set_issue_field` (an issue's status or priority in a chosen Project, an option id or `null`; emits `changed` for the item and wakes the loop so the Sender runs), `priority_icons` and `set_priority_icons`. A `ProjectItemView` carries `write`: `Pending`, `Retrying { error }` or `Rejected { reason }` for the latest change made in pard, `null` once settled. `sources` and `set_sources` carry each chosen Project as `{ id, title }`. Events: `AuthChanged`, `Changed { entity, ids }`, `SyncStatus` (spend and failed reads) and `InitialReadProgress` (each scope's initial read, sent from the engine's listener during `advance`). The `advance` loop sleeps while signed out; otherwise it refreshes the token 5 minutes before it expires, advances with the window's focus as attention, and sleeps until `next_wake` (at most 1 minute) or until a focus change, a sign-in or new sources wake it. A refused token is refreshed once; refused again, the user is signed out. The loop's decisions are a pure function with tests. The bindings are generated to `ui/src/ipc/bindings.ts`.
- `ui`: React 19, TypeScript 6.0 and Vite, built with npm, in the default theme. Three screens in plain React state: sign-in (starts the device flow, shows the code and waits for `authChanged`), the sources picker (nothing checked by default, search with `/`, Up/Down, Space and Enter; under each chosen Project, a `Status · Priority · Cycle` line from `ProjectMapping.tsx`, whose roles each open a keyboard menu of `None` and the fields that can play them, and save through `set_project_mapping`) and the main screen: the issue list, with the initial read per scope from `initialReadProgress` while it runs, then the sync status from `syncStatus` and `changed`, and how many issues the store holds, below it; `useEvent` in `ui/src/ipc/` listens to the generated events.
- `ui/src/store`: the in-memory store (ADR-0006). `store.ts` is pure: `loadStore(snapshot)`, `applyFetched(store, entity, ids, fetched)` (inserts or replaces what the answer holds and drops the ids it left out; `Issues` and `Links` patch issues, `ProjectItems` patches items, `Projects` patches Projects), and the selectors `allProjects`, `projectById`, `allIssues`, `issueById`, `issueByKey` (`owner/name#12`), `issueKey` and `itemsOfIssue` (an issue's Project items with their fields), with indexes built on first use per store version. `sync.ts` runs `snapshot` and each `fetch` one at a time in the order asked, so an older answer never overwrites a newer one. `useStore` in `App` loads it once signed in with sources, keeps it across visits to the picker, loads it again when the sources change and patches it on every `changed`. `edit` applies a change the user just made at once, outside the fetch queue; `refresh` fetches ids again.
- `ui/e2e`: Playwright tests against the Vite dev server, with the Tauri IPC mocked per test. The mock scripts command answers and failures, records calls and fires the generated events. They check what is shown (name, header, theme colors, loaded fonts), the three screens and their keyboard, and save screenshots. The real window is not driven by them.
- `ui/src/screens/IssueList.tsx`: the issue list, the start screen. Grouping, filters, order and focus movement are pure in `issue-list.ts`: `listIssues` (status, priority and cycle from the first chosen Project that holds the issue, through its mapped fields; `Status` and `Priority` by name while its fields are not read yet), `filterIssues` (title text, label, priority, cycle), `buildRows` (a header per non-empty group, in the chosen Projects' status option order, then statuses no Project lists, "No status" and "Closed"), `moveFocus` and `listAction` (the keys, which never fire while typing in a field). `virtual-window.ts` keeps only the rows in view, plus 8 on each side, in the DOM. `J`/`K` or the arrows move, `/` focuses the text filter and `Esc` clears it, then leaves it; `Enter` or a double click opens the issue detail. The cycle menu offers "Any cycle", "No cycle" and the iterations in the Projects' order. Status and priority icons (`ui/src/icons/`) follow the meaning and level of the mapped option; a row shows up to 3 assignee avatars (`Avatar.tsx`, the login's initial when there is no picture). Only a focus change scrolls the list, worked out while rendering so the rows render once; the user's own change that moves the focused issue to another group scrolls with it.
- `ui/src/screens/IssueDetail.tsx`: the issue detail, read-only. `App` keeps the open issue's key; the detail covers the list, which stays mounted (`visibility: hidden`), so `Esc` returns to the same focus, filters and scroll. While an issue is open the list turns `J`/`K` into the next or previous issue in its order and `Esc` into going back (`detailAction` and `stepOpen` in `issue-detail.ts`). `issueDetail` builds what is shown: status, priority and cycle from the first chosen Project (the list's rule, `mappedValues` in `issue-list.ts`), each Project's other fields under its title, assignees, labels with their GitHub color, sub-issues and blocked-by (with key and title when the store holds them; those open by click or `Enter`) and the update date. The description is GitHub-flavoured Markdown through `react-markdown` and `remark-gfm`; raw HTML is parsed by `rehype-raw` and cut to GitHub's safe subset by `rehype-sanitize`'s default schema, and links do not navigate. An open issue a `changed` patch removes goes back to the list.
- Status and priority changes in the UI: `S` and `P` on the focused row, or on the open issue in the detail (also a click on its status or priority), open `FieldMenu.tsx` under the row or the field: a search on top, the Project's options in its order with their icons, a check on the current one; typing filters (ignoring case and accents), the arrows move, `Enter` picks, `Esc` closes and the focus goes back. `field-edit.ts` is pure: `editPlan` finds the item (first chosen Project in source order that holds the issue) and the mapped field, or a note when there is none; `withChange` is the store with the change and a pending write, shown at once through `useStore`'s `edit` before `set_issue_field` answers; `writeNote` turns an item's `write` into the row's 6 px mark and the detail's line under Priority. A refused command fetches the item again and shows its reason where the menu was. With 2,000 issues, about 20 to 30 ms from `Enter` to the new value in the DOM on the Vite dev server.
- `ui/src/keys.ts`: keys across screens. `goKey` reads `G` + letter (`G I` issue list, `G S` sources picker; a `G` waits 1 s), listened to in `App` before the screens' own keys; `isTyping` says when a key lands in a field, where single letters never fire.
- `ui/src/themes`: the five built-in themes as JSON (one value per color token), `applyTheme` that sets them as CSS variables, and `validateTheme` (every token present, AA contrast). Geist and Geist Mono are bundled from Fontsource.
- `Engine::open(Config, Deps)` creates or opens `cache.db` and `state.db` in the data directory, then finishes any write queue entry a crash left halfway. `Deps` carries the `Github` and the `Clock`. `set_sources` and `sources` keep what the user chose to sync (repositories and Projects) in `state.db`; a source kept across a change keeps its schedule and title. `set_sources_with_titles` saves the Projects' titles, `project_titles` reads them, an empty one is learned from GitHub when the Project is read, and a Project's reads are described by it (`items of Project Roadmap`). `set_project_mapping` stores the user's correction. `available()` lists what the user can sync for the picker (`list_available`: GraphQL, 1 point per 100 repositories, most recently pushed first, up to 1,000; the user's and their organizations' Projects), and its spend counts against the Budget. `advance(attention)` runs the Scheduler and returns `next_wake`, the spend, what changed and each failed read with what and why; a second call while one runs returns at once with no work. `snapshot()` reads the chosen sources' issues (with labels, assignees, body, and links as `sub_issues` and `blocked_by`), Project items (fields by name) and Projects (`ProjectInfo`: fields, mapping and `fields_loaded`) through read-only connections (`db::Reader`). The issues are those of the chosen repositories and those of the chosen Projects' items, whatever their repository. `fetch(entity, ids)` reads only those ids and leaves out what is missing or outside the chosen sources. 2,000 issues with 1 KB bodies and 2,000 items: about 17 ms to read and 3 ms to turn into JSON (2.6 MB) in release. `execute(Action)` makes a change (see the write path below) and returns what changed, without waiting on GitHub; `subscribe` arrives with the features that need it. The app turns what `advance` and `execute` changed into one `changed { entity, ids }` per entity (`Changed::by_entity`, `Projects` first).
- `db`: one writer thread per file (`Writer`, not `Clone`), read-only readers with `query_only`, PRAGMAs per file, `cache.db` rebuilt on a schema version change, `state.db` migrations by `user_version`, the FTS5 tokenizer constant.
- `github::real::auth`: sign-in with the OAuth device flow and token refresh, for the `pard` OAuth App (public client ID, no client secret; tokens expire after 8 h, refresh tokens after 6 months). GitHub's answers are parsed by pure functions tested offline; `Token`'s `Debug` and the error messages never show a token. The app stores the token in the OS keychain (`src-tauri/src/keychain.rs`). `reqwest` (rustls, OS certificates) is used only here.
- `github::real`: `RealGithub`, the real adapter, with `viewer` (GraphQL, cost from `rateLimit { cost }`), `list_issues` (REST with `ETag`; a `304` is free; pull requests left out; labels with colors and assignees with avatar URLs) `list_issue_links` (GraphQL, 2 points per page of 100 open issues, measured) and `list_project_items` (REST with `ETag`; one GraphQL query per Project and run, 1 point, finds its owner, number, title and its own fields: single select with options, iteration with active and completed iterations, text, number and date; the rest belong to the issue. An item's issue `content` comes back as a `RemoteIssue`). A GraphQL `NOT_FOUND` error becomes `NotFound`. Status codes map to the port's errors: `401` to `Unauthorized`, `404` to `NotFound`, a `403` with `retry-after` or `x-ratelimit-remaining: 0` and any `429` to `RateLimited` with how long to wait. Every answer, REST or GraphQL and failed ones too, carries the `x-ratelimit-*` headers of its limit; the latest reading per limit (`core` or `graphql`) is kept and returned by `rate_limits`. Answers are read by pure functions tested offline; `scripts/proof/read_issues.rs` proves the calls against GitHub.
- `scripts/proof/sign_in.rs`: signs in against the real GitHub and checks that refresh works without a client secret (`cargo run -p engine --example sign_in`).
- `model`: `RepoRef`, `IssueState`, `RemoteIssue` (with `Label` and `Assignee`), `RemoteProjectItem`, `RemoteIssueLinks`, `RemoteProject` and its fields, `ProjectMapping`, `ProjectInfo`.
- `mapping`: ADR-0013 decision 3. Pure detection on the first read of a Project: status is the built-in `Status` single select, cycle the first iteration field, priority a single select named so in several languages (ignoring case and diacritics), else one whose options name priorities (at least 2 and at least half). Priority levels come from option names, else from option order (top is most urgent); status meanings (backlog, todo, in progress, done, canceled) from names in several languages, unknown meaning todo. The result goes to `state.db` once, so later reads and a deleted `cache.db` keep the user's correction.
- `replica`: `apply_issues` writes issues in one transaction with `UPSERT … WHERE excluded.updated_at > issue.updated_at RETURNING`, so only rows that changed come back (`Changed`). `apply_project` replaces a Project's title and fields (`project`, `project_field`) and reports it only when something differs. `read_cursor` keeps each Reader's `since` and ETag per scope, in `cache.db` so a rebuilt cache starts with a full read.
- `replica::write_queue`: the `write_queue` table in `state.db` with its states, attempts, last error and `not_before`, and the confirmation in three ordered steps (`mark_confirmed`, `apply_response`, `remove`). `take_next` hands the Sender the oldest pending entry, or says to wait while its retry is not due (later entries wait behind it). On open, `recover` finishes every `confirmed` entry, drops `rejected` ones and turns every `sending` entry into `unknown`, so nothing is lost or sent twice. The confirmed response is a `RemoteIssue` or a `RemoteProjectItem`; it replaces a stored copy with the same `updatedAt` (GitHub's counts whole seconds), while reads keep the strictly-newer rule ([ADR-0014](adr/0014-confirmed-write-keeps-reader-cursor.md), proposed).
- `replica::overlay`: what `snapshot` and `fetch` show for Project items: the cache's copy with every unsettled mutation applied in queue order, and `write` set from the latest entry of the item (pending, retrying with the last error, or the reason of a refused one).
- **Write path** (milestone 3, status and priority): `Engine::execute(Action::SetField { issue_id, project_id, role, option_id })` finds the chosen Project, its mapped single-select field and the option, and the issue's item in it, else a typed `ActionError` with nothing queued (`NotInProject`, `ProjectNotChosen`, `NoField`, `UnknownOption`). It keeps the value shown now as the base, drops an earlier refusal of that item, queues a `send::Mutation::SetItemOption` (JSON, with field name, target option and base) and returns the item as changed; a value already shown queues nothing. `advance` runs the Sender before the Readers (`send::send_due` through `Scheduler::send`): one entry at a time, oldest first, paced by the Budget at 40 writes a minute and 250 an hour and held while the GraphQL limit is empty (ADR-0011). Before sending it compares the cache: if GitHub already holds the target, the entry is removed; if GitHub changed the field from the base, GitHub's value wins and the entry is refused with "<field> was changed on GitHub to <value> first". It calls `set_item_field` (`updateProjectV2ItemFieldValue` or `clearProjectV2ItemFieldValue`, 1 point), whose answer asks for the item's `updatedAt`, content and every field value the cache keeps, the Project's own field types only, so it equals a REST read (`scripts/proof/set_item_field.rs`). Success confirms in the three steps and reads nothing (rule 6). A refusal (`Unexpected`, `NotFound`, and the rest) marks the entry `rejected` with GitHub's message, and the overlay shows the base value again. A network failure, `Unauthorized` or GitHub's 5xx keeps the entry and retries after 2 s, doubling up to 5 min, driven by the `Clock`; a rate limit waits for `retry-after` or the reset. Failures to send are reported in `advance`'s failures as "changes sent to GitHub". On open, `send::resume` sends again an `unknown` entry whose mutation is idempotent (setting a field is).
- `sync::issues`: the issues Reader (REST list with `since` and ETag, oldest update first, 100 per page). Run by the Scheduler.
- `sync::project_items`: the Project items Reader (REST `items?q=updated:>=<day>`, 100 per page, with `ETag` while the read fits in one page with room left; `FakeGithub` makes the page's `ETag` from its items only, as GitHub does). The day filter brings back everything changed since the start of that day; the Replica's newer-only upsert turns the repeats into no events. `cache.db` has a `project_item` table with the fields as JSON. The same read saves the Project's title and fields, detects its mapping the first time, and applies the items' issues; a `304` still saves what the adapter already knows (`cached_project`), at no cost.
- `sync::links`: the links Reader (GraphQL open issues with `subIssues` and `blockedBy`, 100 per page, estimated at 2 points per page). No date exists, so every read covers all open issues, every 10 minutes focused and every hour in the background. `replica::apply_links` replaces each issue's set in `issue_link` and reports only the issues whose set changed. A closed issue keeps the links it had.
- `sync::scheduler` and `sync::budget`: `advance(attention)` reads every scope (a repository's issues or links, a Project's items) that is due and returns `next_wake`, the spend and what changed. Due means last read plus the interval: 25 s focused (the PRD's 30 s) and 5 min in the background for issues and Project items, 10 min and 1 h for links, so focusing the window makes stale scopes due at once. The Budget keeps the last hour's spend and stretches every interval in proportion once it passes 30% of a limit (up to 16x). It also keeps the latest `x-ratelimit-*` reading of each limit, which covers the whole account: with less than 30% of a limit left, intervals stretch in proportion too (up to 16x), and with nothing left, the scopes on that limit (issues and Project items on REST, links on GraphQL) wait for its reset while the others go on. Reads stay under half of each per-minute secondary limit (450 REST requests, 1,000 GraphQL points counted as hourly points); a full minute defers the scopes on that limit to when it frees. A `RateLimited` read pauses only its own scope, for `retry-after`, else until `x-ratelimit-reset`, else a minute. Reads run one at a time, so at most two requests are in flight (an `advance` and the sources picker), under ADR-0011's 4. After each `advance` (and each picker listing) the spend and any new reading are added to the hour's row in `rate_usage` (`cache.db`); nothing reads it back yet, the Budget in memory decides.
- Simulated-day test: 10 repositories (issues and links) and 3 Projects, 8 focused hours with an agent change every 2 minutes, 16 background hours with one every 10, alternating issue edits and item moves. It checks that every change reaches the cache once. Peak hour today: 100 REST requests and 872 GraphQL points, against a target of 1,500 each.
- `clock`: `Clock`, `SystemClock` (the only reader of the system time) and `FakeClock`. `Timestamp::to_iso` writes GitHub's date format.
- `github`: the `Github` trait (dyn-compatible: `viewer`, `list_issues` with `Conditional` for `304`, `list_project_items`, `list_issue_links`, `list_available`, `set_item_field`, `cached_project` and `rate_limits`, the latest `RateReading` per `RateResource`), `Usage` and `Metered<T>` for what each call costs, and `FakeGithub`, which keeps repositories, issues, links and Project items in memory, answers ETags, charges each call what GitHub would (a `304` is free) and keeps the total. Tests script its rate-limit readings (`set_rate_limit`), make a repository's reads fail with any error, a rate limit say (`fail_reads_of`), make the next writes fail (`fail_next_writes`) and ask which reads returned an object (`reads_of`). Its writes stamp `updatedAt` from the test's `Clock`. The real adapter maps GitHub's 5xx to `Network` and a GraphQL `RATE_LIMITED` error to `RateLimited`.
- Rules enforced: 1 (architecture test over `cargo metadata`), 2 (a test fails if the HTTP client appears outside `github::real`), 6 (`a_confirmed_write_lands_in_the_cache_and_is_never_read_again` in `crates/engine/src/send/tests.rs`), 4 (ESLint forbids `invoke` and `@tauri-apps/api/core` outside `ui/src/ipc/`; CI fails if the bindings drift), the token rule (an ESLint rule forbids literal colors and font families outside `ui/src/themes/`; a test validates every built-in theme), 9 for the clock (clippy `disallowed-methods`), 10 (clippy `unwrap_used`, `expect_used`) and 12 for Rust.
