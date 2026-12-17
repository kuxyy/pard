# ADR-0012: The issue carries its own planning, and a pard project only groups issues

- **Date:** 2026-12-16
- **Status:** Proposed. Draft for the owner's review; nothing is implemented. If accepted, it replaces [ADR-0011](0011-project-is-the-home-of-the-workflow.md), which stays in force until then.

## Context

[ADR-0011](0011-project-is-the-home-of-the-workflow.md) put status, priority and cycle in a GitHub Project (v2), because an issue had nowhere else to keep them. An issue then only has a status after something adds it to the Project, and that one gap produced most of the setup:

- pard adds issues only while it is open. An issue an agent creates with pard closed stays out of the Project.
- GitHub's Project workflows cannot be turned on through the API, so the user has to do it by hand.
- A token without the `project` scope, such as the default one of `gh`, cannot write Project fields, so many agents cannot move their own issue.
- Sources must ask for a Project per repository, map its fields and explain an initial status.

Since 2026-11-23 GitHub gives every issue a status of its own, in [public preview](https://blog.github.com/changelog/2026-11-23-issue-statuses-and-repository-boards-are-in-public-preview/). The [proof](../api-proof.md#native-issue-planning) showed that an issue created with no extra step is born in Backlog, that a token with only `repo` changes the status, and that the issues read pard already does notices it.

The goal is an app anyone can use with no setup: sign in, choose repositories, work. It must cost the owner nothing per user.

## Decision

1. **Status is the issue's native status.** pard shows GitHub's statuses in GitHub's order and writes them with `setIssueStatus`. It never sets an initial status unless the user picks one: GitHub's default is Backlog.
2. **Priority is a label on the issue:** `priority: urgent`, `priority: high`, `priority: medium` or `priority: low`. pard creates the labels in a repository the first time one is needed, keeps at most one per issue, and shows it as priority, not as a label.
3. **A cycle is a milestone with a due date.** A cycle that covers several repositories is the set of their milestones with the same title.
4. **Estimate is left out** until someone needs it.
5. **A pard project is a saved grouping.** It has a name, an icon and one or more sources. A source is a repository, or a repository narrowed to one label. It holds no status, priority or cycle, so deleting it never loses work, and an issue may show in several projects.
   - An issue created inside a project with a label source gets that label in the same action.
   - An issue in a chosen repository that matches no project shows under "Not in a project", so an issue an agent created without the label is never hidden.
   - Projects are optional. A chosen repository works without one.
6. **Projects live on the user's side.** They are stored in `state.db` first. Sync comes next and is optional: one file in a private repository that pard creates in the user's account (or a team's). It holds only the grouping, never issues or tokens.
7. **GitHub Projects leave the product.** Auto-add, the Project per repository, field mapping, the workflows read and initial status are removed, with no second mode kept. A user who has a Project can turn on GitHub's own "Sync with issue status" in it.
8. **The free app never depends on a server of ours.** A paid, hosted sync may come later, only for what needs a server: instant updates and notifications with the app closed. It gets its own ADR, which would amend [ADR-0001](0001-github-as-backend.md).

## Alternatives considered

- **Keep GitHub Projects and fill the gap with a GitHub Action and a second token:** works with pard closed, but adds a secret and a workflow file to every repository. Rejected as too much setup.
- **Keep both models:** two sources of status, two sets of Readers and writes, and a setting to explain. Rejected.
- **Issue fields for priority:** the better home in principle, with a real type. They belong to the account, not the repository. The test account has none, listing them through the account needs `read:user`, and creating them needs a broader permission. Setting a value was not proven. Labels work today for every token. To be reviewed when fields are proven.
- **Status as labels:** works everywhere, but repeats what GitHub now has natively. Kept only as the fallback below.
- **Our own server as the source of truth:** agents, `gh` and the website would see something else, and the owner would pay per user. Rejected, as in ADR-0001.

## Consequences

- Sources becomes a list of repositories to tick. Sign-in can ask for less: `project` is no longer needed.
- Status is right with pard closed, whoever creates the issue, and GitHub moves it when a pull request or an agent is linked.
- **Statuses are fixed.** GitHub documents no custom ones. A team with its own statuses loses them in pard.
- **The status API is in preview** and may change. All of it stays behind the GitHub adapter. If GitHub withdraws it, status falls back to labels, with the same screens.
- Priority labels are visible in the repository, and creating them needs write access.
- Moving a milestone's date does not change its issues' `updated_at`, so milestones need a Reader of their own with a free `304` probe.
- About 5,500 lines of engine code and tests exist only for GitHub Projects and would go, plus their screens. The item Reader's work moves into the issues Reader.
- The sidebar's scope, views and Overview (ADR-0011 decision 9) are rebuilt on pard projects. Saved views become local. The readme overview goes.

## Plan if accepted

Each step leaves a working app.

1. Read and write the native status, priority labels and milestones, with `FakeGithub` support.
2. Add pard projects in `state.db`, with "Not in a project", and point the sidebar, list and board at them.
3. Offer a one-time copy from each chosen GitHub Project: status by name, priority to labels, iterations to milestones. It shows what will change before it writes, and leaves the Project untouched.
4. Remove the GitHub Projects code, its screens and the `project` scope.
5. Add sync through the private repository.

## Still to prove

- The same status calls on a private repository, on an organization's repository and with pard's own OAuth token.
- Issues created before statuses existed: GitHub documents that they may have none.
- Two machines writing the sync file at the same time.
