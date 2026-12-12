# ADR-0013: The Project is the home of the workflow, and pard adds new issues to it

- **Date:** 2026-12-10
- **Status:** Accepted; decision 7 superseded by [ADR-0017](0017-auto-add-does-not-depend-on-githubs.md) (2026-12-11)

## Context

On GitHub, status, priority, estimate and cycle are fields of a Project (v2), not of a repository. A repository has only open or closed, labels and milestones. A Project sits above repositories, at the account or organization: it gathers issues from any number of them, and a repository can feed several Projects.

Until now pard only read Projects the user already had. That leaves three gaps:

- A user who links only repositories has no status, priority or cycle at all, so the issue list and the board have nothing to group or sort by. Needing a Project before pard is useful is a barrier to starting.
- Each existing Project names its fields and options freely: only `Status` exists in every Project, and its options are renamed at will. Priority is just another single-select field, and the owner's own test Project calls it `Prioridade`. pard cannot tell from the API which field means priority, nor which status option means done.
- Issues are often created outside pard: on github.com and, above all, by agents through GitHub's MCP server. Such an issue lives only in its repository until something adds it to the Project, so an agent reading the Project does not see it.

The API proof for issue #5 ([api-proof.md](../api-proof.md#create-and-adapt-projects)) showed that pard can create Projects, their fields and options, link repositories and add issues, but that GitHub's built-in workflows cannot be turned on through the API. "Auto-add to project", which adds new issues from a repository, is set up only on github.com, covers one repository per workflow and allows one workflow per Project on the Free plan. The API says whether a workflow is on and when it was last edited, but not which repository it watches. Each Project item records who added it (`creator`); items added by GitHub's workflows show a bot.

The PRD's mapping from Linear also says "Team = Repository". That holds for numbering (`#123`), labels and permissions, but the workflow, the part a Linear team owns, lives in the Project.

## Decision

1. **The Project is the home of the workflow.** Status, priority, estimate and cycle come from a Project. An issue in a repository with no Project shows as "No status" and "No priority".
2. **pard creates Projects in its own default.** Choosing repositories offers, in one step and as the default path, to create a Project for them with Status (Backlog, Todo, In progress, In review, Done, Canceled), Priority (Urgent, High, Medium, Low), a cycle (iteration) and an estimate (number). It is never required: the user can go on with repositories only.
3. **pard imports existing Projects and adapts to them.** For each chosen Project, pard maps its fields to its own concepts and stores the mapping per Project in `state.db`. Status is the built-in `Status` field and the cycle is the iteration field, both found by type. Priority is found by field name in several languages, then by option names (P0 to P4, Urgent to Low). Status option meaning is found by name, and the option order comes from the Project. What was found is shown where the Project is chosen, and one click corrects it; a field not found shows a hint there, never a blocking step.
4. **pard adapts a Project to itself only when asked.** For an imported Project it can offer to add what is missing, such as a priority field or a cycle. Adapting an existing single-select field sends its existing option ids back, so item values are kept.
5. **An issue created in pard goes into the Project in the same action**, with the status and priority chosen when creating it. The repository is the Project's only linked one, else the last one used.
6. **pard adds new issues to the Project by itself (auto-add), on by default.** When a sync finds an open issue in a repository linked to the Project that is not in the Project, pard adds it. The Project's own "Item added to project" workflow, when on, sets its status; otherwise pard sets the Project's first status option. This runs while pard is open and catches up on what was created while it was closed.
7. **pard learns which repositories GitHub's auto-add covers and stays out of them.** While the Project's "Auto-add to project" workflow is off, pard adds new issues from every linked repository at once. While it is on, pard decides per repository:
   - **Covered:** a new issue from the repository entered the Project added by GitHub's automation. pard adds nothing from it.
   - **Not covered:** a new issue from the repository was still outside the Project one sync cycle after pard saw it. pard adds it, and from then on adds that repository's new issues at once.
   - **Not known yet:** pard waits one sync cycle before adding, as above.

   Sub-issues are left out of this learning, because GitHub's "Auto-add sub-issues to project" workflow, on in every new Project, adds them through the same automation whatever their repository. When the auto-add workflow is turned off or edited (its last edit date changes), pard forgets what it learned and starts again.
8. **Agent instructions and GitHub's auto-add are optional.** pard never writes to a repository's `AGENTS.md` or any agent file on its own; on request it shows a snippet that tells agents to add the issues they create to the Project and set status and priority through the MCP server's Projects tools. Creating a Project shows an optional hint, with a link to its Workflows page, to turn on GitHub's auto-add, which then quiets pard's for the repository it covers.
9. Creating and changing Projects, and adding issues to them, are writes: they arrive with the write queue in milestone 3.

## Alternatives considered

- **Keep reading only existing Projects:** no writes to Projects, but a user without a Project gets no workflow, and every Project with unusual names needs manual setup. Rejected.
- **Ask the user to map every Project's fields by hand:** deterministic, but it puts a setup step in front of every Project, including those whose fields are obvious. Rejected in favor of detection with correction.
- **Add an issue to the Project only when it is first triaged in pard:** no writes for issues nobody touches, but an issue an agent creates stays outside the Project, where the agent cannot see its status. Rejected.
- **Require an instruction in every repository's `AGENTS.md`:** the only way an agent's issue arrives with its priority set, but it forces content into the user's repositories and depends on each agent following it. Kept as an option (decision 8).
- **Rely only on GitHub's auto-add:** it works with pard closed, but it is turned on by hand and covers one repository per workflow. Kept as an option that pard defers to (decisions 7 and 8).

## Consequences

- One write per new issue in a repository GitHub's auto-add does not cover. Dozens of issues a day stay far below the 80 per minute and 500 per hour content limits, half of which [ADR-0011](0011-budget-covers-secondary-limits.md) leaves to the agents.
- Issues created while pard is closed join the Project when it opens, unless GitHub's auto-add already did.
- New Projects start with "Auto-close issue" on, so setting Done in pard closes the issue; pard says so where the Project is created.
- To confirm in milestone 3, with GitHub's auto-add turned on once by hand in the test Project: that the items it adds show the `github-project-automation` bot as creator, and that editing the workflow changes its `updatedAt`. Decision 7 depends on both.
- The token pard signs in with requests `repo project read:org`; the proof ran with a `gh` token, so the first real write in milestone 3 confirms the grant.
- The mapping per Project and what pard learned about auto-add are local state: deleting `state.db` loses them, and pard finds them again.
