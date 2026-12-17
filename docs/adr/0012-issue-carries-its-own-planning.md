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
   - **Status and pull request are separate.** In review works with no pull request. Reviewed work with nothing left to do goes to Done.
   - **An issue with an open linked pull request shows one state chip, whatever its status.** It names what the pull request waits for, first match wins: Draft, Checks failed, Changes requested, Conflicts, Checks running, Needs review, Blocked, Ready to merge. The issue and the Pull requests page use the same rule, so `pr_group` changes with it: "Approved" stops being a group, because an approved pull request either is ready or shows what still holds it.
2. **Priority is GitHub's native Priority issue field**, read from the repository and set with `setIssueFieldValue`, or in `createIssue` itself. The field belongs to the repository's owner, so pard finds it by name and uses the owner's own options and order.
   - If the owner has no Priority field, pard says so once and links to the owner's "Issue fields" settings page on GitHub, where one button creates the starter fields. Everything else works without it.
3. **A cycle is a milestone with a due date.** A cycle that covers several repositories is the set of their milestones with the same title.
4. **Estimate is the native Effort field** (High, Medium, Low) when the owner has it. pard does not ask for it when it is missing.
5. **A pard project is a saved grouping.** It has a name, an icon and one or more sources. A source is a repository, or a repository narrowed to one label. It holds no status, priority or cycle, so deleting it never loses work, and an issue may show in several projects.
   - An issue created inside a project with a label source gets that label in the same action.
   - An issue in a chosen repository that matches no project shows under "Not in a project", so an issue an agent created without the label is never hidden.
   - Projects are optional. A chosen repository works without one.
6. **Projects live on the user's side.** They are stored in `state.db` first. Sync comes next and is optional: one file in a private repository that pard creates in the user's account (or a team's). It holds only the grouping, never issues or tokens.
7. **GitHub Projects leave the product.** Auto-add, the Project per repository, field mapping, the workflows read and initial status are removed, with no second mode kept. A user who has a Project can turn on GitHub's own "Sync with issue status" in it.
8. **The free app never depends on a server of ours.** A paid, hosted sync may come later, only for what needs a server: instant updates and notifications with the app closed. It gets its own ADR, which would amend [ADR-0001](0001-github-as-backend.md).
   - Custom planning data stays on GitHub as issue fields, so agents and the website see it. Hosting status or fields ourselves, or building them per customer, is out.

## Alternatives considered

- **Keep GitHub Projects and fill the gap with a GitHub Action and a second token:** works with pard closed, but adds a secret and a workflow file to every repository. Rejected as too much setup.
- **Keep both models:** two sources of status, two sets of Readers and writes, and a setting to explain. Rejected.
- **Labels for priority:** work for every token and need no account setup, but clutter the repository's labels and have no type or order. Rejected once the native field was proven.
- **Status as labels:** works everywhere, but repeats what GitHub now has natively. Kept only as the fallback below.
- **Our own server as the source of truth:** agents, `gh` and the website would see something else, and the owner would pay per user. Rejected, as in ADR-0001.

## Consequences

- Sources becomes a list of repositories to tick. Sign-in can ask for less: `project` is no longer needed.
- Status is right with pard closed, whoever creates the issue, and GitHub moves it when a pull request or an agent is linked.
- **Statuses are fixed.** The API has no call to create or edit one, and GitHub's staff [answered](https://github.com/orgs/community/discussions/212171) on 2026-11-19 that they "are fixed to this set". Only the issue's status within the set changes. A team's own stages could be a single-select issue field, which does accept custom options but does not open or close the issue.
- **The status API is in preview** and may change. All of it stays behind the GitHub adapter. If GitHub withdraws it, status falls back to labels, with the same screens.
- The first use of priority takes one click on GitHub by the repository's owner. pard could create the field, but the API asks for the `user` scope, broader than it should request from everyone. Starter fields are visible only to the owner and collaborators, unless the owner makes them public.
- Moving a milestone's date does not change its issues' `updated_at`, so milestones need a Reader of their own with a free `304` probe.
- About 5,500 lines of engine code and tests exist only for GitHub Projects and would go, plus their screens. The item Reader's work moves into the issues Reader.
- The sidebar's scope, views and Overview (ADR-0011 decision 9) are rebuilt on pard projects. Saved views become local. The readme overview goes.

## Plan if accepted

Each step leaves a working app.

1. Read and write the native status, priority, effort and milestones, with `FakeGithub` support.
2. Add pard projects in `state.db`, with "Not in a project", and point the sidebar, list and board at them.
3. Offer a one-time copy from each chosen GitHub Project: status by name, priority to the native field, iterations to milestones. It shows what will change before it writes, and leaves the Project untouched.
4. Remove the GitHub Projects code, its screens and the `project` scope.
5. Add sync through the private repository.

## Still to prove

- Whether a pull request's `reviewDecision` is filled in when the repository does not require reviews. If not, the review stage reads the reviews themselves.
- Setting a status and a priority in a private repository, in an organization's repository and with pard's own OAuth token. Private and organization repositories already answer the same list of statuses.
- Issues created before statuses existed: GitHub documents that they may have none.
- Two machines writing the sync file at the same time.
