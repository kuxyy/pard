# ADR-0004: GitHub's rate limit is a budget with a 30% target and secondary-limit pacing

- **Date:** 2026-12-08
- **Status:** Accepted

## Context

Without webhooks ([ADR-0001](0001-github-as-backend.md)), the app periodically reads issues, Projects, PRs, checks, runs, releases, notifications and documents. GitHub enforces both primary hourly limits (5,000 GraphQL points/hour and 5,000 REST requests/hour per user) and secondary limits ([REST](https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api), [GraphQL](https://docs.github.com/en/graphql/overview/rate-limits-and-query-limits-for-the-graphql-api)):

- At most 100 concurrent requests (REST and GraphQL together).
- At most 2,000 GraphQL points and 900 REST points per minute.
- At most 80 content-generating requests per minute and 500 per hour.

The owner's coding agents use the same account through `gh` and MCP, spending from the same primary and secondary allowances. A bulk action over 100 issues would blow past 80 writes/minute on its own.

## Decision

The app is designed to stay below **30% of each primary hourly limit** on a normal day with 10 active repositories, and under **half of each secondary limit**, leaving the rest to the agents.

1. **Cheap probe before an expensive read.** Whenever possible, use REST with `ETag` or `Last-Modified`: an authenticated `304` does not count against the limit. Only when something changed does the reader fetch details.
2. **Attention sets the frequency.** Short intervals only for what is on screen, belongs to you or your agents, or is in progress. Everything else reads on a long interval, and every interval grows when the window loses focus.
3. **No re-fetch after our own writes** ([ADR-0005](0005-optimistic-writes-without-refetch.md)).
4. **Budget in the engine (primary and secondary limits).**
   - Each reader declares its interval and estimated cost. The engine records spend in `rate_usage`, reads `x-ratelimit-*` headers and GraphQL `rateLimit` (which include agent usage), stretches intervals proportionally when spend exceeds 30% or less than 30% remains for the account, and pauses that limit when exhausted.
   - Reads stay under half of each per-minute secondary limit (450 REST requests, 1,000 GraphQL points) and run at most 4 concurrent requests.
   - The Sender paces content-generating writes under half of each secondary limit: **40 per minute and 250 per hour**.
   - On a `403` or `429` from a secondary limit, the Budget honors `retry-after` (or `x-ratelimit-reset`, else 1 minute) and pauses only the work that hit the limit.
5. **Simulated-day test.** A deterministic test runs a full day of use against `FakeGithub` (including a 100-issue bulk action) and fails if hourly usage exceeds 30% or per-minute peaks exceed the secondary-limit caps.

## Alternatives considered

- **Fixed interval for everything:** simple, but either spends too much or delays what matters. Rejected.
- **React only when the limit runs low or on `403`/`429`:** works until an agent or a bulk action triggers throttling and the two fight over the limit. Rejected.

## Consequences

- Every new reader needs a cost estimate and joins the simulated-day test.
- The PRD's latency targets (30 s, 60 s, 15 s) apply to focused items; the rest may arrive later.
- A bulk action over 100 issues shows progress while the queue drains (~2.5 minutes unbatched, or faster when aliased GraphQL mutations batch up to 20 per request).

## Amendments

- **2026-12-09:** Extended the Budget to cover GitHub's secondary limits: 40 writes/min, 250 writes/h, max 4 concurrent reads, per-minute read caps, and `retry-after` handling (formerly ADR-0011).
- **2026-12-10:** Budget also reads `x-ratelimit-*` headers across the whole account (counting agents), stretching intervals below 30% remaining and pausing when exhausted.
