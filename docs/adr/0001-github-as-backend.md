# ADR-0001: GitHub is the whole backend

- **Date:** 2026-12-08
- **Status:** Accepted

## Context

The app wants a first-class issue-tracking experience without the cost and the 250-issue limit of paid trackers. GitHub already stores issues, Projects, PRs, Actions, releases and files, has a complete API and an official MCP server that agents use.

## Decision

GitHub is the only backend. The app has no server, no remote database and no account of its own. Everything that must be shared with agents, with `gh` or with the website lives on GitHub. On disk, the app keeps only a cache and its own state ([ADR-0003](0003-sqlite-cache-and-local-state.md)).

## Alternatives considered

- **Own server with webhooks:** instant updates, but hosting, cost and one more piece to maintain, for a single user. Rejected for the first version.
- **Own backend syncing to GitHub:** would duplicate the source of truth, and agents would see something else. Rejected.

## Consequences

- Without webhooks, everything arrives by polling, and GitHub's rate limit becomes the scarce resource ([ADR-0004](0004-rate-limit-budget.md)).
- Whatever GitHub doesn't model (snoozing a notification, a draft) can only exist on local disk.
