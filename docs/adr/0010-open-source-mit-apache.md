# ADR-0010: Open source under MIT or Apache-2.0, at the user's option

- **Date:** 2026-12-09
- **Status:** Accepted

## Context

The repository was private. A private repository on GitHub's free plan has 2,000 Actions minutes per month, and macOS minutes count ten times, so running CI on Windows, macOS and Linux for every PR would run out within days. The app has no server and no secrets in the code: each user's token stays on their machine, and the OAuth device flow only needs a public client ID.

## Decision

- The repository becomes public.
- Dual license, MIT or Apache-2.0 at the user's option, the Rust ecosystem's convention. Contributions are dual licensed the same way (see the README).
- Pull requests from outside are not accepted yet ([CONTRIBUTING.md](../../CONTRIBUTING.md)).
- The repository is in English: code, comments, commits, issues and docs. Agents still talk to the owner in Portuguese, keeping technical terms in English ([AGENTS.md](../../AGENTS.md)).

## Alternatives considered

- **Stay private, CI only on Linux for PRs and the three OSes on merge:** works, but Windows and macOS bugs show up late. Rejected.
- **GPL-3.0:** prevents closed forks, but limits reuse of the engine and is not the norm for Rust crates. Rejected.

## Consequences

- Actions are free on all three OSes.
- Everything written in issues and commits is public: no content from other projects or work goes here.
- Actions workflows from forks need approval before running, `pull_request_target` is never used with secrets, and signing secrets (later) only exist in `main` and tag workflows.
- Commits use the GitHub `noreply` email.
