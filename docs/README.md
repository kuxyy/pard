# Documentation

The source of truth for product, architecture and decisions. At the root, [AGENTS.md](../AGENTS.md) says how to work and [progress.md](../progress.md) summarizes the current session. Tasks live in GitHub issues.

| Document | Contents |
|---|---|
| [prd.md](prd.md) | Problem, goal, user, principles, screens, keyboard, out of scope, definition of done |
| [roadmap/](roadmap/README.md) | Milestone index and open questions; one file per milestone |
| [architecture.md](architecture.md) | Parts, system design rules and what enforces each one, folders, data model, sync |
| [polling.md](polling.md) | Current polling intervals, conditional `304` strategy, and idle rate-limit cost per Reader |
| [api-proof.md](api-proof.md) | What was proven against the real GitHub API and what is still to prove |
| [glossary.md](glossary.md) | One name per thing, as used in code, docs and IPC |
| [design.md](design.md) | Visual identity, themes, typography, icons, component measurements and the Figma map |
| [adr/](adr/README.md) | Decisions: ADRs and the log of smaller decisions |

## How to maintain

- Open question or pending item: a GitHub issue (an open decision gets the `decision` label) or an entry under "Open questions" in the roadmap. An answered question becomes a decision in `adr/`.
- One document per subject. If a document starts covering two subjects, split it.
