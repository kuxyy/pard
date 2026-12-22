# AGENTS.md

Rules for any agent working in this repository (Claude Code, Codex, Orca workers). `CLAUDE.md` only points here.

## Language

- Talk to the user in Brazilian Portuguese.
- Keep technical terms in English when talking (commit, write queue, rate limit, seam, snapshot). Do not translate jargon.
- Everything that goes into the repository is in English: code, comments, commits, issues, PRs and docs.

## Before you start

1. Read `progress.md`, the [glossary](docs/glossary.md) and the doc for the topic (index in [docs/README.md](docs/README.md)).
2. Check `git status` and `git log -3`. If someone else has uncommitted changes, stop and ask.
3. Each agent works on its own branch. With several agents in parallel, each one in its own worktree.

## How to work

- State your assumptions. If the request can be read more than one way, show the options instead of picking one silently.
- Make the smallest change that solves the problem. No unrelated refactoring: point out someone else's dead code, don't delete it.
- Before coding, write down the input, the expected output and how to check it. Decide the validation too: `tests`, `screenshots` (appearance or wording still needs a human eye) or `user` (needs action on a real account or real data).
- The request sets the bar. Don't add gates, checks or review rounds it didn't ask for. A pre-existing problem becomes one line in the report, not a blocker.
- Every new behavior has an automated test. Prove the new test fails when the code is wrong: break the code on purpose, run the test, restore the code.
- Only say "done" with the command you ran and its result. If you can't verify, say so.

## Tests

- Deterministic and offline. In engine tests, GitHub is `FakeGithub`, with fixed scenarios. Real network only in `scripts/proof/`, never in the suite.
- Rules, sync and writes are tested in the Rust engine, in memory. The UI tests only what depends on it: keyboard, focus and what is shown.
- Run the targeted tests for what changed. The full suite runs in CI.

## Rules enforced by machines

A rule goes into prose here only if nothing can enforce it. If something can, it becomes a lint, a type or a test, and the error message says how to fix it. The incident story goes into the test, not into this file. The system design rules, and what enforces each one, are in [docs/architecture.md](docs/architecture.md#rules).

| Rule | Enforced by |
|---|---|
| No lint or format warnings | `cargo clippy -- -D warnings`, `cargo fmt --check`, ESLint `--max-warnings 0`, `tsc --noEmit` |
| Dependencies point inward (`ui` → `app` → `engine`) | architecture test over `cargo metadata` |
| IPC only through generated types | CI regenerates the types and fails on any diff; ESLint forbids `invoke(` outside `ui/src/ipc/` |
| Colors and fonts only through semantic tokens | ESLint forbids literal colors outside the tokens file; a test checks that every theme has every token and passes WCAG AA contrast |
| Type only through the scale tokens (`ui/src/themes/scale.css`), in CSS and inline styles | ESLint `pard/no-literal-type` |
| Corners and shadows (no `drop-shadow()`) only through tokens, in CSS and inline styles | ESLint `pard/no-literal-shape` |
| Durations and easings only through the scale tokens, in CSS and inline styles | ESLint `pard/no-literal-motion` |
| A height or width equal to a `--size-*` token is written as the token, in CSS and inline styles | ESLint `pard/no-literal-size` |
| Monospace only for code and git, through the utilities in `ui/src/base.css` | ESLint `pard/mono-only-for-code` |
| Only the two bundled faces paint: controls inherit the page's type (one reset in `ui/src/base.css`), and source text uses no character outside the bundled font subsets (arrows, `↵`, `⌘`: use an icon) | ESLint `pard/no-unbundled-glyph`, `font-family` through `pard/no-literal-colors-*`; `ui/e2e/fonts.spec.ts` asks Chromium (CDP) and WebKit (width detection and `document.fonts`, the engine of the Tauri window on Linux) which face painted every text on every screen; Appearance refuses a font that does not paint |
| Every generated theme passes AA | a grid over the generator's inputs in `ui/src/themes/generate.test.ts` |
| Empty, loading and waiting screens use `<EmptyState>` | ESLint `pard/empty-state` flags such text written into a block element |
| Scrollbars are styled once, in `ui/src/base.css` | ESLint `pard/scrollbar-styles` flags `scrollbar-color`, `scrollbar-width` and `::-webkit-scrollbar*` in any other CSS file |
| A menu grows from the button that opened it: `placeBox` places it and positioning code sets `--surface-origin`, never CSS | ESLint `pard/surface-origin` |
| Signed-in pages render inside one `<AppShell>`: no other `<main>` or `screen` layout | ESLint `pard/one-shell` (it names the full-window screens) |
| A button never prints its shortcut: it goes in the button's `<Tooltip>` | ESLint `pard/shortcut-in-tooltip` |
| Hover hints use `<Tooltip>`, never the native `title` attribute | ESLint `pard/no-native-title` (`<iframe>` is exempt: its `title` names it) |
| Drop-downs use `<Select>`, never a native `<select>` | ESLint `pard/no-native-select` |
| Text the user writes is Markdown, typed in `<MarkdownEditor>` from `ui/src/editor/`: no `<textarea>` elsewhere | ESLint `pard/markdown-editor` (a field that is not Markdown says why in place) |
| A GitHub body (description, comment, review, release notes) is drawn by `<RichText>`; only it imports the Markdown packages | ESLint `pard/rich-text` |
| A pill's words go in `.pill-text`, which centers them with its icon | ESLint `pard/pill-text` |
| Keyboard shortcuts are declared, read and drawn only in `ui/src/shortcuts/`; screens name them by id | ESLint `pard/shortcuts-module` |
| No `unwrap`, `expect` or direct clock reads outside tests | clippy `unwrap_used`, `expect_used`, `disallowed-methods` |
| A confirmed write is never re-fetched | engine test with `FakeGithub` |
| A simulated day stays under 30% of each rate limit | engine test with `FakeGithub` |
| An idle Reader spends nothing: a free `304` probe first, then cross-repository GraphQL batching (ADR-0004) | engine test with `FakeGithub`; a read that still spends needs an allowlist entry with its proven reason |
| A click never waits: no engine lock that a click waits for is held across a network `.await`; a fresh detail opens with no request | engine test `a_click_is_served_while_a_long_advance_is_in_flight` and `opening_a_detail_already_read_asks_for_nothing` (`crates/engine/tests/instant_detail.rs`), `FakeGithub::gate_next_call` |
| A detail the person can open from a visible list is already in memory: opening it asks GitHub nothing; the warm-up stays inside the Budget | engine tests `crates/engine/tests/warm_up.rs` and `crates/engine/tests/detail_kinds.rs` (every detail kind, every item of a visible list), e2e `ui/e2e/instant-detail.spec.ts` and `ui/e2e/detail-kinds.spec.ts`, ESLint `pard/detail-requests` (detail requests only through `ui/src/detail/request.ts`) |
| No tokens, private keys or private `.env` files in commits or tracked files | `.githooks/` (`git config core.hooksPath .githooks`) and CI `secrets` job (`scripts/check-secrets.sh`) |

Never disable or work around a rule. An exception goes in place, with the reason written next to it. If a rule looks wrong, say so.

*Enforced today: lint and format, dependencies point inward, IPC only through generated types, colors and fonts only through semantic tokens, type, shape, motion, sizes and monospace only through the scale, in CSS and inline styles, only the two bundled faces paint (`ui/e2e/fonts.spec.ts`, `pard/no-unbundled-glyph`), every generated theme passes AA (`the generator stays readable over the whole range of its inputs` in `ui/src/themes/generate.test.ts`), empty states through `<EmptyState>`, scrollbars styled only in `ui/src/base.css`, `--surface-origin` set by positioning code only, one app shell, shortcuts in tooltips, shortcuts only in `ui/src/shortcuts/`, no native `title`, no native `<select>`, a pill's words in `.pill-text`, GitHub bodies through `<RichText>`, text the user writes through `<MarkdownEditor>`, no `unwrap`, `expect` or direct clock reads, a confirmed write is never re-fetched (`a_confirmed_write_lands_in_the_cache_and_is_never_read_again` in `crates/engine/src/send/tests.rs`), a simulated day with every Reader stays under 30% (`a_day_with_every_reader_over_ten_repositories_stays_under_thirty_percent` in `crates/engine/tests/simulated_day.rs`), idle Readers spend nothing outside their allowlist (`idle_readers_spend_nothing_unless_allowlisted` in `crates/engine/tests/idle_reader_budget.rs`), a click never waits for a cycle of `advance` and a fresh detail opens with no request (`crates/engine/tests/instant_detail.rs`), a detail that can be opened from a list is already in memory (`crates/engine/tests/warm_up.rs`, `detail_kinds.rs`), and no tokens or private `.env` files in commits or tracked files (`.githooks/` + CI `secrets` job via `scripts/check-secrets.sh`).*

## Docs

- Product behavior changed: [docs/prd.md](docs/prd.md). Structure or communication changed: [docs/architecture.md](docs/architecture.md). A milestone moved: [docs/roadmap/README.md](docs/roadmap/README.md) and `progress.md`.
- An architecture decision becomes a new ADR in `docs/adr/`, one ADR per topic. A smaller decision becomes one line in the log in [docs/adr/README.md](docs/adr/README.md). When an accepted ADR is adjusted later, edit it directly so its Decision stays current and record the change with its date in the `## Amendments` appendix.
- Don't create `.md` files outside `docs/` and the existing root files. Working notes go to your scratchpad or to the issue.
- UI: follow [docs/design.md](docs/design.md). The Figma rules are there: at most 3 calls per task, and never `get_metadata` on page `8:2`.

## Tracking

- Tasks and open questions are GitHub issues in `kuxyy/pard`. The issue status is the official one.
- `progress.md` is only the session summary: current milestone, what is in progress, next step. Don't copy issue status into it.
- Issue descriptions are short and written for people. Details for agents go at the end, inside `<details><summary>Agent notes</summary> … </details>`.

## Commits and PRs

- `type(area): what changed`, present tense, lowercase. Types: `feat`, `fix`, `docs`, `test`, `refactor`, `chore`. Areas: `engine`, `sync`, `write`, `ui`, `app`, `docs`, `ci`.
- In the body: `Refs #N` or `Fixes #N`, the verification command and its result.
- PR body up to 40 lines: Why, What changed, Out of scope, Risks, Verification.
- No `--force`, `--no-verify`, push to `main` or new PR without an explicit request.

## Commands

Rust (the toolchain is pinned in `rust-toolchain.toml`):

- Targeted tests: `cargo test -p engine` (one test: `cargo test -p engine <name>`).
- Lint and format: `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings`.
- IPC bindings: `cargo test -p pard` regenerates `ui/src/ipc/bindings.ts`; commit the result.
- Proofs against the real GitHub (never in the suite): `cargo run -p engine --example <name>`, sources in `scripts/proof/`.

UI (npm, from the repository root):

- Install: `npm --prefix ui ci`.
- Lint and types: `npm --prefix ui run lint` and `npm --prefix ui run typecheck`.
- Tests: `npm --prefix ui test` (Node's test runner, files `*.test.ts`).
- UI tests in a browser: `npm --prefix ui run e2e` (Playwright against its own Vite dev server on port 1430, never one already running, with the Tauri IPC mocked in `ui/e2e/tauri-mock.ts`). Parallel runs in other worktrees set `E2E_PORT` to a free port. Screenshots go to `ui/test-results/`. The font spec also runs in WebKit (`--project=webkit`). First time on a machine: `npx --prefix ui playwright install chromium webkit`.

Which font the real engine paints (WebKit2GTK, the Tauri window on Linux; never in the suite): `/usr/bin/python3 -I scripts/proof/webkitgtk-fonts.py [--build] [--png FILE]` (the system python has `gi`).

Open the app: `npx --prefix ui tauri dev` (starts the UI dev server and the window).

Release: only on the owner's request. The steps are at the top of `.github/workflows/release.yml`. Never commit the updater's private key.

CI (`.github/workflows/ci.yml`) runs only on pull requests into `main`. It runs the Rust checks on Windows, macOS and Linux, fails if the committed bindings differ from the generated ones, and runs the UI checks.
