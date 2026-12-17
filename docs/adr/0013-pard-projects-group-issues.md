# ADR-0013: A pard project only groups issues, on the user's side

- **Date:** 2026-12-16
- **Status:** Accepted

## Context

With planning on the issue ([ADR-0012](0012-issue-carries-its-own-planning.md)), a repository is enough to work. Two needs remain: following several repositories as one thing, and splitting one repository into parts different people or agents work on.

pard is open source and free to use without limits. It must not cost the owner per user, and nobody should need a service of ours to use it. The model is Obsidian's: the whole app is free, your data is yours, and paying buys convenience.

## Decision

1. **A pard project is a saved grouping:** a name, an icon and one or more sources. A source is a repository, or a repository narrowed to one label. It holds no status, priority or cycle, so deleting it never loses work, and an issue may show in several.
2. **Projects are optional.** A chosen repository works without one.
3. **Labels split a repository**, because a label stays on the issue, where agents and teammates see it. An issue created inside a label source gets that label in the same action.
4. **Nothing is hidden.** An issue in a chosen repository that no project holds shows under "Not in a project", such as one an agent created without the label.
5. **A project is the scope of navigation:** its own list, board and filters. All issues stays as the one list across everything.
6. **Projects live in `state.db`** ([ADR-0003](0003-sqlite-cache-and-local-state.md)). Without sync they stay on that computer.
7. **Sync is optional and uses the user's own GitHub:** one file in a private repository pard creates when asked (`pard-data`), holding the projects and nothing else, never issues or tokens. Sharing with a team is inviting people to that repository. Each project carries its own date, the newest wins project by project, and a deleted one leaves a mark so it does not come back.
8. **The free app never depends on a server of ours.** A paid, hosted sync may come later, only for what needs a server: instant updates and notifications with the app closed. It gets its own ADR and charges for what costs money to run, never for the number of projects.

## Alternatives considered

- **GitHub Projects as the grouping:** brings back the setup ADR-0012 removed. Rejected.
- **A hosted database from the start** (Firebase, Cloudflare): free tiers would hold the first users, but tokens, privacy and uptime become the owner's problem before anyone asked for it. Rejected for now.
- **Splitting by folder or by assignee:** an issue has no folder, and people change. Rejected.
- **A gist for sync:** cannot be shared with a team. Rejected.

## Consequences

- Sync is not instant: a change shows on another computer at its next read.
- Two people editing the same project at the same time keep the newest version of that project.
- An agent that forgets the label does not break anything, but someone has to file the issue.
