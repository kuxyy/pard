# ADR-0011: The rate-limit budget also covers GitHub's secondary limits

- **Date:** 2026-12-09
- **Status:** Accepted. Partially supersedes [ADR-0004](0004-rate-limit-budget.md) (point 4).

## Context

[ADR-0004](0004-rate-limit-budget.md) budgets only the hourly primary limits: 5,000 GraphQL points and 5,000 REST requests. GitHub also enforces secondary limits ([REST](https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api), [GraphQL](https://docs.github.com/en/graphql/overview/rate-limits-and-query-limits-for-the-graphql-api)), which may change without notice:

- No more than 100 concurrent requests, REST and GraphQL together.
- No more than 2,000 GraphQL points and 900 REST points per minute.
- No more than 80 content-generating requests per minute and 500 per hour. These include what is done on the website, so the owner's agents spend the same allowance.

A bulk action over 100 issues (milestone 4) is 100 mutations: it exceeds 80 per minute on its own.

## Decision

1. The Budget tracks the per-minute and concurrent limits as well as the hourly ones.
2. The Sender paces writes so the app's own content-generating requests stay under half of each limit: 40 per minute and 250 per hour. The rest is left to the agents.
3. Reads never run more than 4 requests at a time.
4. On a `403` or `429` from a secondary limit, the Budget honors `retry-after` (or `x-ratelimit-reset`) and pauses only the work that hit the limit.
5. Sending several mutations in one GraphQL request (aliases) waits for [API proof, part 2](../api-proof.md#part-2) to show how such a request counts against these limits.

## Alternatives considered

- **React only to `403` and `429`:** simple, but a bulk action would hit the limit every time, and the agents would hit it too. Rejected.

## Consequences

- A bulk action shows progress while the queue drains: 100 issues take about two and a half minutes.
- The simulated-day test also checks the per-minute peaks, with a bulk action over 100 issues.
