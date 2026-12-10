# Progress

Session summary: current milestone, what is in progress, next step. The official status lives in the GitHub issues; milestones live in the [roadmap](docs/roadmap/README.md). Whoever closes the session updates this file.

Updated on 2026-12-10.

## Current milestone

2. List and detail. Milestone 1 (read engine) is done on branch `feat/1-finish`.

## State of the branches

- Local `main` holds milestone 1 so far plus the brand assets (logo, app icon, favicon, subheader, cherry-picked from `chore/brand-alpha`). The full CI passed locally on it: 85 Rust tests; UI typecheck, lint, 17 tests, build and 12 e2e tests.
- Not pushed: `origin/main` is still at the end of milestone 0b. The repository is private, so CI minutes cost money; push only when the owner asks, and run the CI checks locally.
- The `feat/1-*` and `docs/0b-rules-to-milestones` branches are all in `main` and can be deleted.

## Done in milestone 1

- Readers: issues (REST, `since` and `ETag`), Project items (REST with `ETag`; an unchanged Project is free) and links (GraphQL, 2 points per page). The Scheduler with intervals by attention, the Budget, and the simulated-day test (peak hour: 360 GraphQL points, 235 REST requests, against 1,500 each).
- The real adapter for every call of the port, proven read-only against GitHub (`scripts/proof/read_issues.rs`). Sign-in with the OAuth device flow and refresh without a client secret (`scripts/proof/sign_in.rs`), for the `pard` OAuth App.
- Facade: `Engine::open(cfg, deps)`, sources kept in `state.db`, `available()` for the picker, and `advance`.
- App: token in the OS keychain, sign-in that copies the code and opens the browser, the `advance` loop driven by window focus, and the events `AuthChanged`, `Changed` and `SyncStatus`.
- Screens: sign-in, sources picker (nothing chosen by default, keyboard-first) and a placeholder main screen with the sync status.
- The owner signed in through the window on Windows and the first sync ran.
- Rate limits measured from the `x-ratelimit-*` headers and kept per hour in `rate_usage`; the Budget stretches when the account runs low and holds a limit until its reset. Secondary limits ([ADR-0011](docs/adr/0011-budget-covers-secondary-limits.md)): a `RateLimited` read pauses only its own scope for `retry-after`, and reads stay under half of each per-minute limit (on branch `feat/1-finish`).
- Initial read with progress: each scope reports waiting, reading (pages and items so far, page total when known) and done through the `InitialReadProgress` event; the main screen shows it per scope while it runs (on branch `feat/1-finish`).
- The database matches the website after the initial read, read-only, for the owner's account (`scripts/proof/db_matches_site.rs`, on branch `feat/1-finish`).
- API checks made on 2026-12-10 are in [api-proof.md](docs/api-proof.md#milestone-1-checks).

## Next step

Merge `feat/1-finish` into `main`, then milestone 2. Milestone 0b still needs the app opened on macOS and Linux.

## Notes for the next session

- Real writes for proofs go only to the test Project "teste marco 0" and test issues in `kuxyy/pard`, and are undone. Never set Status to Done there: the Project's workflow closes the issue.
- The Figma Starter plan refuses `get_screenshot` once its MCP call limit is reached; use the measurements in [design.md](docs/design.md).
