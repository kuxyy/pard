# Glossary

One name per thing: the same in code, docs, agent briefs and IPC. When talking to the user in Portuguese, agents keep these terms in English.

| Term | GitHub API | Meaning |
|---|---|---|
| Repository | `Repository` | Where issues, PRs, Actions, releases and documents live. |
| Project | — | A pard project: a saved grouping with a name, an icon and sources. Holds no planning (ADR-0013). |
| Project source | — | What a project takes in: a repository, or a repository narrowed to one label. |
| Planning | `Issue` | What an issue says about its own work: status, priority, estimate and milestone (ADR-0012). |
| Status | `Issue.status` | Backlog, Todo, In progress, In review, Done, Not planned. Done and Not planned close the issue. |
| Priority, estimate | `IssueFieldSingleSelect` | The owner's Priority and Effort issue fields. The screen says Estimate. |
| GitHub Project | `ProjectV2` | A GitHub Project (v2). Not part of pard; only a place to copy planning from. |
| Milestone | `Milestone` | A GitHub milestone, with or without a due date; across repositories, the ones with the same title. It plays the part of a cycle. Not a roadmap milestone of this project. |
| Issue | `Issue` | A task, identified as `repository#number`. |
| Sub-issue | `subIssues` | A child issue, native link. |
| Dependency | `blockedBy` / `blocking` | "Blocks" and "blocked by", native link. |
| PR | `PullRequest` | Pull request. |
| Review | `PullRequestReview` | Approval, change request or comment from a reviewer. |
| Check | `CheckRun` and `StatusContext` | Result of a verification on a PR's head commit. The summary is `statusCheckRollup`. |
| Workflow | `Workflow` | An Actions workflow file. |
| Run | `WorkflowRun` | One execution of a workflow. |
| Job | `WorkflowJob` | Part of a run, with steps and a log. |
| Release | `Release` | A published version, tied to a tag. |
| Notification | `Notification` (thread) | An item in GitHub's inbox. |
| Document | `.md` file (blob) | A Markdown file in the repository's documents folder. |
| Cache | — | `cache.db`: what came from GitHub. Can be deleted. |
| Local state | — | `state.db`: what only the app knows (write queue, snooze, drafts, projects, themes, preferences). |
| Write queue | — | Pending mutations in `state.db`, sent in order, each with the base value of the fields it changes. States: pending, sending, confirmed, rejected, unknown (ADR-0008). |
| Engine | — | The Rust crate with the model, sync, write queue and GitHub client. |
| Facade | — | The engine's small public interface: `open`, `snapshot`, `fetch`, `execute(Action)`, `subscribe`, `advance` (ADR-0008). |
| Advance | — | One step of the engine's time, called by the app: runs the due Readers and the Sender, returns `next_wake`. The engine spawns no task of its own. |
| Replica | — | The engine module that owns `cache.db` and the write queue: visible value = remote value + pending mutations (overlay). |
| Sender | — | Sends the write queue to GitHub, paced by the budget, and hands each answer to the Replica (`settle`). |
| Event bus | — | Carries `changed { entity, ids }` from the Replica to `subscribe`, coalesced per `advance`. |
| Source | — | A repository the user chose to sync. Kept in `state.db`. |
| Project scope | — | What pard shows inside a project: the issues its sources take in. "Not in a project" holds the rest of the chosen repositories (ADR-0013). |
| PR state | `reviewDecision`, `mergeable`, `statusCheckRollup` | The one thing an open PR waits for, shown on its issue and as its group in the list (ADR-0012). |
| Reader | — | A periodic read of one kind of GitHub data, with a declared interval and cost. |
| Probe | — | A cheap call (ETag, `Last-Modified`) that only says whether something changed. |
| Rate-limit budget | `rateLimit`, `x-ratelimit-*` | Usage target for GitHub's rate limits: 30% of each. |
| Token (design) | — | A semantic design value (`bg/app`, `text/primary`, `accent`, `font/ui`). A theme is a set of token values. |
| Theme | — | A JSON file with a value for every color token, plus name and kind (light or dark). |
