# Milestone 1: Read engine

- **Status:** Done (2026-12-10)
- **Depends on:** Milestone 0b

## Goal

Bring issues and Projects from GitHub into the cache and keep them up to date, within the rate-limit budget.

## Deliverables

- Sign-in with the OAuth device flow, token in the OS keychain.
- Initial read with progress.
- The three incremental reads: issues, Project items and links.
- Rate-limit budget: intervals by attention, usage measured from headers, `rate_usage`.

## How to check

- Test with `FakeGithub`: the database matches the scenario.
- Against the real repository, the database matches the website. Done on 2026-12-10 with `scripts/proof/db_matches_site.rs` ([API proof, milestone 1 checks](../api-proof.md#milestone-1-checks)).
- Simulated-day test under 30% of each limit. The 30% is a target, not a blocker: if the app needs more, change the number with a line in the [decision log](../adr/README.md) instead of working around the test.

## Out of this milestone

- PRs, Actions, Releases, notifications and documents.

## Questions and risks

- Links without dates grow with the number of issues (open question 2).
- Project items were first read with GraphQL, which has no `304`: each Project cost at least 144 points per focused hour. They moved to the REST API with `ETag`, where an unchanged Project is free ([API proof, milestone 1 checks](../api-proof.md#milestone-1-checks)). The simulated day now peaks at 360 GraphQL points (the links) and 235 REST requests. The open part: whether a `304` counts toward the secondary limits (900 points per minute for REST); at 25 s, 10 Projects make 24 requests per minute.

## References

- [architecture.md › Sync](../architecture.md#sync)
- [ADR-0004](../adr/0004-rate-limit-budget.md)
