# ADR-0014: The Project is the home of the workflow, and pard adds new issues to it

- **Date:** 2026-12-10
- **Status:** Accepted. Supersedes [ADR-0013](0013-project-is-the-home-of-the-workflow.md).

## Context

[ADR-0013](0013-project-is-the-home-of-the-workflow.md) made the Project the home of the workflow and added an issue to the Project only when it was first triaged in pard. The API proof for issue #5 ([api-proof.md](../api-proof.md#create-and-adapt-projects)) then showed that GitHub's built-in workflows cannot be turned on through the API: "Auto-add to project" is set up only on github.com, and on the Free plan a Project has one auto-add workflow, which watches one repository.

Issues are often created outside pard: by the user on github.com and, above all, by agents through GitHub's MCP server. Under ADR-0013 such an issue stays outside the Project until someone triages it, so an agent reading the Project does not see it. The owner rejected that on 2026-12-10.

What did not change since ADR-0013: on GitHub, status, priority, estimate and cycle are fields of a Project, which gathers issues from any number of repositories; each Project names its fields and options freely, so pard cannot tell from the API which field means priority.

## Decision

1. **The Project is the home of the workflow.** Status, priority, estimate and cycle come from a Project. An issue in a repository with no Project shows as "No status" and "No priority".
2. **pard creates Projects in its own default.** Choosing repositories offers, in one step and as the default path, to create a Project for them with Status (Backlog, Todo, In progress, In review, Done, Canceled), Priority (Urgent, High, Medium, Low), a cycle (iteration) and an estimate (number). It is never required.
3. **pard imports existing Projects and adapts to them.** For each chosen Project, pard maps its fields to its own concepts and stores the mapping per Project in `state.db`: status is the built-in `Status` field and the cycle is the iteration field, both found by type; priority is found by field name in several languages, then by option names; status option meaning is found by name and the option order comes from the Project. What was found is shown where the Project is chosen, and one click corrects it; a field not found shows a hint there, never a blocking step.
4. **pard adapts a Project to itself only when asked.** For an imported Project it can offer to add what is missing, such as a priority field or a cycle. Adapting an existing single-select field sends its existing option ids back, so item values are kept.
5. **An issue created in pard goes into the Project in the same action**, with the status and priority chosen when creating it. The repository is the Project's only linked one, else the last one used.
6. **pard adds new issues to the Project by itself (auto-add), on by default.** When a sync finds an open issue in a repository linked to the Project that is not in the Project, pard adds it. The Project's own "Item added to project" workflow, when on, sets its status; otherwise pard sets the Project's first status option. This runs while pard is open and catches up on what was created while it was closed.
7. **GitHub's auto-add takes precedence.** When pard reads that the Project's "Auto-add to project" workflow is on, its own auto-add stops acting at once and becomes a safety net: it adds only an issue still outside the Project one sync cycle after pard first saw it. The API says whether the workflow is on but not which repository it watches, so this keeps the other repositories of a Project with several covered, while a Project with one repository sees no extra writes.
8. **Agent instructions are optional.** pard never writes to a repository's `AGENTS.md` or any agent file on its own. On request it can show a snippet that tells agents to add the issues they create to the Project and set status and priority through the MCP server's Projects tools.
9. Creating and changing Projects, and adding issues to them, are writes: they arrive with the write queue in milestone 3.

## Alternatives considered

- **Add an issue to the Project only when it is first triaged in pard** (ADR-0013 decision 5): no writes for issues nobody touches, but an issue an agent creates stays outside the Project, where the agent cannot see its status. Rejected by the owner.
- **Require an instruction in every repository's `AGENTS.md`:** the only way an agent's issue arrives with its priority already set, but it forces content into the user's repositories and depends on each agent following it. Kept as an option, decision 8.
- **Rely only on GitHub's auto-add:** it works with pard closed, but it is turned on by hand and covers one repository per Project on the Free plan. Kept as an option that takes precedence, decision 7.

## Consequences

- One write per new issue in a linked repository. Dozens of issues a day stay far below the 80 per minute and 500 per hour content limits, half of which ADR-0011 leaves to the agents.
- Issues created while pard is closed join the Project when it opens, unless GitHub's auto-add already did.
- Creating a Project shows an optional hint, with a link to its Workflows page, to turn on GitHub's auto-add; turning it on there quiets pard's.
- New Projects start with "Auto-close issue" on, so setting Done in pard closes the issue; pard says so where the Project is created.
- The token pard signs in with requests `repo project read:org`; the proof ran with a `gh` token, so the first real write in milestone 3 confirms the grant.
