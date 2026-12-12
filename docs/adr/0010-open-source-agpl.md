# ADR-0010: Open source under AGPL-3.0-only

- **Date:** 2026-12-09
- **Status:** Accepted

## Context

A private repository on GitHub's free plan has 2,000 Actions minutes per month, and macOS minutes count ten times, so running CI on Windows, macOS and Linux for every PR would run out within days. The app has no server and no secrets in the code: each user's token stays on their machine, and the OAuth device flow only needs a public client ID.

## Decision

- The repository is licensed under the GNU Affero General Public License v3.0 (`AGPL-3.0-only`), keeping the app open source while preventing closed-source forks and proprietary hosted wrappers of the engine.
- Pull requests from outside are not accepted yet ([CONTRIBUTING.md](../../CONTRIBUTING.md)).
- The repository is in English: code, comments, commits, issues and docs. Agents talk to the owner in Brazilian Portuguese, keeping technical terms in English ([AGENTS.md](../../AGENTS.md)).
- The repository becomes public when the owner decides to publish it.

## Alternatives considered

- **Stay private forever, CI only on Linux for PRs and three OSes on merge:** Windows and macOS bugs show up late. Rejected long-term.
- **MIT / Apache-2.0:** standard in the Rust ecosystem, but allows closed-source forks and proprietary commercialization without contributing back. Replaced by AGPL-3.0-only before publishing.
- **FSL-1.1 / PolyForm Noncommercial:** restricts commercial competition or commercial use directly, but is source-available rather than OSI-approved open source (and noncommercial terms would also block developers from using pard at work). Rejected.

## Consequences

- Once public, Actions are free on all three OSes; while still private, CI checks run locally and pushes happen only when the owner asks.
- Everything written in issues and commits must be safe to publish: no content from other projects or work goes here.
- Actions workflows from forks require approval before running, `pull_request_target` is never used with secrets, and signing secrets (later) exist only in `main` and tag workflows.
- Commits use the GitHub `noreply` email.

## Amendments

- **2026-12-11:** Clarified that the repository remains private during early milestones (running CI checks locally) until the owner chooses to publish it.
- **2026-12-12:** Switched the license from dual MIT/Apache-2.0 to `AGPL-3.0-only` while the repository is still private, to prevent closed-source forks and proprietary hosted forks without blocking developers from using pard at work or requiring a commercial license up front.
