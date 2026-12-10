# Milestone 1: Read engine

- **Status:** To do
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
- Against the real repository, the database matches the website.
- Simulated-day test under 30% of each limit. The 30% is a target, not a blocker: if the app needs more, change the number with a line in the [decision log](../adr/README.md) instead of working around the test.

## Out of this milestone

- PRs, Actions, Releases, notifications and documents.

## Questions and risks

- Links without dates grow with the number of issues (open question 2).

## References

- [architecture.md › Sync](../architecture.md#sync)
- [ADR-0004](../adr/0004-rate-limit-budget.md)
