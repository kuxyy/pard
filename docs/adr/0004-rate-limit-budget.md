# ADR-0004: GitHub's rate limit is a budget with a 30% target and secondary-limit pacing

- **Date:** 2026-12-08
- **Status:** Accepted

## Context

Without webhooks ([ADR-0001](0001-github-as-backend.md)), the app periodically reads issues, PRs, checks, runs, releases, notifications and documents. GitHub enforces both primary hourly limits (5,000 GraphQL points/hour and 5,000 REST requests/hour per user) and secondary limits ([REST](https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api), [GraphQL](https://docs.github.com/en/graphql/overview/rate-limits-and-query-limits-for-the-graphql-api)):

- At most 100 concurrent requests (REST and GraphQL together).
- At most 2,000 GraphQL points and 900 REST points per minute.
- At most 80 content-generating requests per minute and 500 per hour.

The owner's coding agents use the same account through `gh` and MCP, spending from the same primary and secondary allowances. A bulk action over 100 issues would blow past 80 writes/minute on its own.

## Decision

The app is designed to stay below **30% of each primary hourly limit** on a normal day with 10 active repositories, and under **half of each secondary limit**, leaving the rest to the agents.

1. **Cheap probe before an expensive read.** An authenticated `304` to `If-None-Match` does not count against the limit (`If-Modified-Since` is not enough on every endpoint). Every periodic read picks the first of these that GitHub allows, and only when something changed does it fetch details:
   1. A conditional REST read with `ETag` (`If-None-Match`, a free `304`), either the read itself or a probe before a GraphQL read.
   2. When no free probe exists (a check's completion moves no date and no `ETag` the app polls), one GraphQL request across repositories (`nodes(ids: [...])` or aliased queries) instead of one per repository.
   3. Only when neither is possible, a periodic read per repository that spends while nothing changes, with the API limitation proven in [api-proof.md](../api-proof.md) and the read allowlisted, with its reason and its most per read, in the idle-reader test.
2. **Attention sets the frequency.** Short intervals only for what is on screen, belongs to you or your agents, or is in progress. Everything else reads on a long interval, and every interval grows when the window loses focus.
3. **No re-fetch after our own writes** ([ADR-0005](0005-optimistic-writes-without-refetch.md)).
4. **Budget in the engine (primary and secondary limits).**
   - Each reader declares its interval and estimated cost. The engine records spend in `rate_usage`, reads `x-ratelimit-*` headers and GraphQL `rateLimit` (which include agent usage), stretches intervals proportionally when spend exceeds 30% or less than 30% remains for the account, and pauses that limit when exhausted.
   - Reads stay under half of each per-minute secondary limit (450 REST requests, 1,000 GraphQL points) and run at most 4 concurrent requests.
   - The Sender paces content-generating writes under half of each secondary limit: **40 per minute and 250 per hour**.
   - Reads a screen asks for (a pull request's detail, an Actions run's jobs, a release comparison or its notes) obey the same Budget. While a limit they spend is held they wait, shown as loading, and the engine wakes when it is free.
   - On a `403` or `429` from a secondary limit, the Budget honors `retry-after` (or `x-ratelimit-reset`, else 1 minute) and pauses only the work that hit the limit.
5. **Simulated-day test.** A deterministic test runs a full day of use against `FakeGithub` (including a 100-issue bulk action) and fails if hourly usage exceeds 30% or per-minute peaks exceed the secondary-limit caps.
6. **Idle-reader test.** A deterministic test warms every Reader over 10 repositories against `FakeGithub`, then lets one focused and one background hour pass with nothing changing on GitHub. It fails if any call spends that is not allowlisted, or if an allowlisted call spends more per read or per hour than its entry allows (`crates/engine/tests/idle_reader_budget.rs`).

## Alternatives considered

- **Fixed interval for everything:** simple, but either spends too much or delays what matters. Rejected.
- **React only when the limit runs low or on `403`/`429`:** works until an agent or a bulk action triggers throttling and the two fight over the limit. Rejected.

## Consequences

- Every new reader needs a cost estimate and joins the simulated-day test. A reader that spends while idle also needs an entry in the idle-reader test, which a review can question.
- The PRD's latency targets (30 s, 60 s, 15 s) apply to focused items; the rest may arrive later.
- A bulk action over 100 issues shows progress while the queue drains (~2.5 minutes unbatched, or faster when aliased GraphQL mutations batch up to 20 per request).

## Amendments

- **2026-12-09:** Extended the Budget to cover GitHub's secondary limits: 40 writes/min, 250 writes/h, max 4 concurrent reads, per-minute read caps, and `retry-after` handling (formerly ADR-0011).
- **2026-12-10:** Budget also reads `x-ratelimit-*` headers across the whole account (counting agents), stretching intervals below 30% remaining and pausing when exhausted.
- **2026-12-13:** Point 1 became an ordered hierarchy for periodic reads (free `304` probe, then cross-repository GraphQL batching, then a proven and allowlisted per-repository read), and point 6 added the idle-reader test that enforces it. The audit behind it is the Reader schedule and idle-cost table in [polling.md](../polling.md) (issue #30).
- **2026-12-17:** The Budget holds every read a screen asks for; until then only a pull request's detail waited for the per-minute share.
- **2026-12-17:** The warm-up (point 1's batching applied to details). So that opening a detail never waits, the open pull requests on screen and the 30 most recently updated ones have their whole detail read in the background: `nodes(ids:)` batches of ten, one point each (measured: 20 pull requests still cost one point, 23 cost two; [api-proof.md](../api-proof.md#opening-a-pull-request-one-query-and-batches-for-the-warm-up)), at most one batch per `advance` cycle, only after the lists were read, while GraphQL is free and the Budget is not stretched, and never for a pull request with a write in flight (ADR-0005). A detail is read again only when the PR's `updated_at` moved, which the list's free `304` probe finds: an idle hour costs nothing. The latest 30 runs' jobs are read the same way, three per cycle, once each. Measured by `warming_a_busy_day_adds_under_ten_percent_of_the_graphql_limit_an_hour` (`crates/engine/tests/warm_up.rs`): 10 repositories of 40 PRs, a tenth of them moving every 20 minutes, the busiest hour goes from 31 to 34 points; the test fails past 500 points (10% of the limit) added or 1,500 (30%) in all.
