# ADR-0013: The Project is the home of the workflow; pard creates Projects and imports existing ones

- **Date:** 2026-12-10
- **Status:** Superseded by [ADR-0014](0014-project-home-with-auto-add.md)

## Context

On GitHub, status, priority, estimate and cycle are fields of a Project (v2), not of a repository. A repository has only open or closed, labels and milestones. A Project sits above repositories, at the account or organization: it gathers issues from any number of them, and a repository can feed several Projects.

Until now pard only read Projects the user already had. That leaves two gaps:

- A user who links only repositories has no status, priority or cycle at all, so the issue list and the board have nothing to group or sort by. Needing a Project before pard is useful is a barrier to starting.
- Each existing Project names its fields and options freely: only `Status` exists in every Project, and its options are renamed at will. Priority is just another single-select field, and the owner's own test Project calls it `Prioridade`. pard cannot tell from the API which field means priority, nor which status option means done.

The PRD's mapping from Linear also says "Team = Repository". That holds for numbering (`#123`), labels and permissions, but in practice the workflow, the part a Linear team owns, lives in the Project.

## Decision

1. **The Project is the home of the workflow.** Status, priority, estimate and cycle come from a Project. An issue in a repository with no Project shows as "No status" and "No priority".
2. **pard creates Projects in its own default.** Choosing repositories offers, in one step and as the default path, to create a Project for them with the fields pard knows: Status (Backlog, Todo, In progress, In review, Done, Canceled), Priority (Urgent, High, Medium, Low), a cycle (iteration) and an estimate (number). It is never required: the user can go on with repositories only.
3. **pard imports existing Projects and adapts to them.** For each chosen Project, pard maps its fields to its own concepts and stores the mapping per Project in `state.db`. Status is the built-in `Status` field and the cycle is the iteration field, both found by type. Priority is found by field name in several languages, then by option names (P0 to P4, Urgent to Low). Status option meaning is found by name, and the option order comes from the Project. What was found is shown where the Project is chosen, and one click corrects it; a field not found shows a hint there, never a blocking step.
4. **pard can adapt a Project to itself, only when asked.** For an imported Project it can offer to add what is missing (a priority field, a cycle). This writes to the user's Project, so it is always an explicit action.
5. **An issue joins the Project when it is first triaged.** Setting a status or priority on an issue that is not in the Project adds it there first, with no extra screen. Issues never touched are not added, which spends no writes on them.
6. Creating and changing Projects are writes: they arrive with the write queue in milestone 3, after an API proof of the calls they need.

## Alternatives considered

- **Keep reading only existing Projects:** no writes to Projects, but a user without a Project gets no workflow, and every Project with unusual names needs manual setup. Rejected.
- **Ask the user to map every Project's fields by hand:** deterministic, but it puts a setup step in front of every Project, including those whose fields are obvious. Rejected in favor of detection with correction.

## Consequences

- Creating and editing Projects needs write permission on Projects for the GitHub App pard signs in with. If the current grant lacks it, users must authorize again.
- The API proof must answer: creating a Project with its fields and options, linking it to repositories, and whether GitHub's built-in Project workflows (auto-add new issues from a repository, set Done on close) can be enabled through the API. If they cannot, decision 5 covers new issues.
- The mapping per Project is local state: deleting `state.db` loses it, and detection rebuilds it the next time.
- The PRD's Linear table changes: the Linear team splits between the repository (numbering, labels) and the Project (workflow).
