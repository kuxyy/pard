# Progress

Session summary: current milestone, what is in progress, next step. The official status lives in the GitHub issues; milestones live in the [roadmap](docs/roadmap/README.md). Whoever closes the session updates this file.

Updated on 2026-12-10.

## Current milestone

2. List and detail. Milestone 1 (read engine) is done.

## State of the branches

- Local `main` holds milestone 1 and milestone 2 so far (store, list, detail, navigation). The full local check passed on it: `cargo fmt --check`, clippy `-D warnings`, `cargo test --workspace` (91 engine tests plus the rest); UI lint, typecheck, 52 tests, build and 29 e2e tests.
- Not pushed: `origin/main` is still at the end of milestone 0b. The repository is private, so CI minutes cost money; push only when the owner asks, and run the CI checks locally.
- `feat/1-finish` and `feat/2-list-detail` are in `main` and can be deleted.

## Done in milestone 1

Readers (issues, Project items, links), Scheduler, Budget with rate limits measured from headers (`rate_usage`) and secondary limits ([ADR-0011](docs/adr/0011-budget-covers-secondary-limits.md)), sign-in with the device flow, token in the keychain, initial read with progress per scope, and the database matching the website read-only (`scripts/proof/db_matches_site.rs`). Details in [api-proof.md](docs/api-proof.md#milestone-1-checks) and the [roadmap](docs/roadmap/01-read-engine.md).

## Done in milestone 2

- In-memory store in the UI (`ui/src/store/`), loaded from `Engine::snapshot()` and patched by `changed { entity, ids }` through `fetch`. Bodies are in the snapshot.
- Issue list grouped by status, filtered by text, label and priority, virtualized (under 60 rows in the DOM with 2,000 issues). `J`/`K`, arrows, `/`, `Enter`, `Esc`.
- Read-only issue detail with Markdown (`react-markdown` + `remark-gfm`, raw HTML shown as text) and a side panel. `G I` and `G S`.
- Measured on Windows (Chromium, dev server, 2,000 issues): opening an issue 25 ms (target 100 ms); app offline to list 197 ms (target 1 s).
- Status and priority markers are temporary dots and rings: the icon curation waits for the owner.

## Waiting for the owner

1. **Icon curation** ([design.md › Proposal](docs/design.md#proposal-2026-12-09-awaiting-the-owners-approval)): approve or change the proposal. It is the last milestone 2 deliverable besides the Linux measurement.
2. **Field names:** status and priority are found by the field names `Status` and `Priority`. The owner's test Project uses `Prioridade`, so it is not recognised. Options: store field types and let the user map fields, or match more names.
3. **Status order:** groups follow a fixed order because the cache does not keep the Project's option order. Store it?
4. **Cycle filter:** missing, because the cache keeps the iteration title but not the field type (same change as item 2).
5. **Labels and assignees:** the cache keeps label names only (no colors) and no assignees.
6. **Project issues from repositories not chosen:** their items have no title. Read those issues too?
7. **Project names:** the snapshot has none, so the detail says "Project 1", "Project 2", and the initial read shows the Project's node id.
8. **Raw HTML in Markdown** is shown as text, which differs from GitHub.
9. Small decisions taken in this session are in the [decision log](docs/adr/README.md) (first chosen Project wins for status, "No status" and "Closed" groups, the `G` mapping, the per-minute read limit at half of GitHub's, the account-wide reading stretching intervals). Each is reversible.

## Next step

- The owner answers the list above. Then: icons, the field-mapping change if chosen, and the Linux scroll measurement to close milestone 2.
- Milestone 0b still needs the app opened on macOS and Linux.

## Notes for the next session

- Real writes for proofs go only to the test Project "teste marco 0" and test issues in `kuxyy/pard`, and are undone. Never set Status to Done there: the Project's workflow closes the issue.
- The Figma Starter plan refuses `get_screenshot` once its MCP call limit is reached; use the measurements in [design.md](docs/design.md).
