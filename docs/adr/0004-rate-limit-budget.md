# ADR-0004: GitHub's rate limit is a budget with a 30% target

- **Date:** 2026-12-08
- **Status:** Accepted. Partially superseded by [ADR-0011](0011-budget-covers-secondary-limits.md) (point 4).

## Context

Without webhooks ([ADR-0001](0001-github-as-backend.md)), the app periodically reads issues, Projects, PRs, checks, runs, releases, notifications and documents. GitHub gives 5,000 points per hour on GraphQL and 5,000 requests per hour on REST, per user. The owner's agents use the same account through `gh` and MCP, so they probably spend the same limit (to be checked in [API proof, part 2](../api-proof.md#part-2)).

## Decision

The app is designed to stay below **30% of each limit** on a normal day with 10 active repositories, leaving the rest to the agents.

1. **Cheap probe before an expensive read.** Whenever possible, use REST with ETag or `Last-Modified`: a `304` response means nothing changed and, when authenticated, doesn't count against the limit. Only when the probe reports a change does the reader fetch details, preferably in a single GraphQL query.
2. **Attention sets the frequency.** Short intervals only for what is on screen, what belongs to you or your agents, and what is in progress (a running run, a PR with pending checks). Everything else reads on a long interval. When the window loses focus, every interval grows.
3. **No re-fetch after our own writes** ([ADR-0005](0005-optimistic-writes-without-refetch.md)).
4. **Budget in the engine.** Each reader declares its interval and estimated cost. The engine measures real usage from the `x-ratelimit-*` headers and the GraphQL `rateLimit` field, stores it in `rate_usage` and stretches intervals when the target is exceeded. The Settings screen shows the usage.
5. **Simulated-day test.** A test runs a day of use against `FakeGithub`, counting cost, and fails above the target.

## Alternatives considered

- **Fixed interval for everything:** simple, but either spends too much or delays what matters. Rejected.
- **React to the limit only when it runs low:** fine until the day an agent spends a lot and the two fight over it. Rejected.

## Consequences

- Every new reader needs a cost estimate and joins the simulated-day test.
- The PRD's latency targets (30 s, 60 s, 15 s) apply to what is in focus; the rest may arrive later.
