# ADR-0011: The Project is the home of the workflow and the scope of navigation, and pard adds open issues to it

- **Date:** 2026-12-10
- **Status:** Accepted (renumbered from ADR-0013 on 2026-12-12).

## Context

On GitHub, status, priority, estimate and cycle are fields of a Project (v2), not of a repository. A repository only has open/closed, labels and milestones. Reading existing Projects alone left three gaps:

- Linking only repositories gave no status, priority or cycle at all.
- Existing Projects name their fields and options freely (e.g. `Prioridade`), so pard cannot guess them from fixed English names alone.
- Issues created outside pard (on github.com or by coding agents via MCP) stay outside the Project until something adds them.
- The navigation was organized by kind of thing (issues, PRs, Actions), with the Project only as a filter. With several repositories and Projects chosen, everything showed up in one mixed list. Linear separates the work into containers with their own issues, views and documents.

The API proof ([api-proof.md](../api-proof.md#create-and-adapt-projects)) showed that pard can create Projects, fields, options, link repositories and add issues, and that `addProjectV2ItemById` is idempotent. However, GitHub's built-in workflows cannot be turned on via API, their filters are not exposed, and "Auto-add to project" covers one repository per workflow (one per Project on Free).

## Decision

1. **The Project is the home of the workflow.** Status, priority, estimate and cycle come from a Project. An issue in no chosen Project shows as "No status" and "No priority".
2. **Every chosen repository is linked to a chosen Project.** Adding a repository in Sources links it to a Project: by default pard creates a new one for it, or the user links it to an existing Project (one Project can hold several repositories). A repository cannot be chosen on its own. pard creates Projects in its own default: Status (`Backlog`, `Todo`, `In progress`, `In review`, `Done`, `Canceled` — keeping GitHub's built-in option ids for `Todo`, `In Progress` and `Done` so GitHub's workflows stay on), Priority (`Urgent`, `High`, `Medium`, `Low`), Cycle (iteration) and Estimate (number), adding the linked repositories' open issues.
3. **pard imports existing Projects and maps their fields.** On first read, pard detects Status (built-in `Status` field), Cycle (first iteration field), Priority (by name in several languages or option names) and Estimate (number field named estimate/points/size), storing the mapping per Project in `state.db`. The mapping is shown under each Project in Sources and corrected in one click; missing fields never block Save.
4. **pard adapts an imported Project only when asked.** It can offer to add missing Priority, Cycle or Estimate fields. Updating a single-select field always sends existing option ids back so item values are preserved.
5. **An issue created in pard goes into the Project in the same action** ([ADR-0005](0005-optimistic-writes-without-refetch.md)), using the Project's only linked repository or the last one used.
6. **pard's auto-add is independent of GitHub's and always on.** There is no per-Project switch. After each sync, every open issue (including older ones) of a linked, chosen, and read repository missing from the Project is queued as a background write (`Priority::Background`), batched 20 per aliased GraphQL request.
   - pard does **not** read GitHub's "Auto-add to project" workflow or try to learn which repositories it covers.
   - Because `addProjectV2ItemById` is idempotent, an item GitHub already added settles pard's queued add from the cache (or on the next read) without a call, or returns the existing item.
   - A closed or missing issue drops its queued add without a call; removing the Project drops only background adds (never user-promoted ones).
   - Closed issues are not added to the Project: they are already read (`state=all`) and are shown in the Project's scope (decision 9) without a write.
7. **One source for initial status.** GitHub's "Item added to project" workflow is read with the Project layout:
   - While it is **on**, GitHub decides: pard sends no status on auto-adds (or on the new-issue form when left on default) and learns the workflow's status from the first read of confirmed adds it queued no status for.
   - While it is **off**, pard decides: the status chosen in Sources (or the first option) is used for auto-adds and as the new-issue form default. pard never overwrites a status already set on GitHub.
8. **Agent snippets and GitHub's auto-add are optional.** pard never edits `AGENTS.md` on its own; on request it offers a snippet for agents. GitHub's "Auto-add to project" is never a step after creating a Project: Sources explains it (useful only while pard is closed) next to a link to the Project's Workflows page.
9. **The Project is the scope of navigation, in two layers: account → Project.** The sidebar lists the chosen Projects. Inside a Project, the issue list, the board, its views and its documents show only that Project's work: its items plus every issue, open or closed, of its linked repositories. The repository is an attribute of an issue (a column and a filter), not a level of navigation.
   - Views are the Project's own GitHub views (`ProjectV2View`: layout, filter, grouping), read from GitHub, not stored by pard.
   - Documents are the Project's `readme` as its overview page, plus the Markdown documents of its linked repositories ([ADR-0007](0007-documents-as-markdown-in-repo.md)).
   - Pull requests, Actions and Releases can be scoped to the Project's linked repositories. The Inbox stays global: it answers "what needs me now" across everything.
   - An issue in several Projects appears in each, with that Project's workflow. "All issues" stays as the one list across every Project.

## Alternatives considered

- **Read-only Projects / manual field mapping:** blocks users without a Project or adds setup friction to obvious Projects. Rejected.
- **Learn which repositories GitHub's auto-add covers** (original decision 7): dropped issues in realistic cases — "Auto-add sub-issues" uses the same bot, filter edits do not change workflow `updatedAt`, and old issues look new without `created_at`. Rejected in favor of unconditional idempotent auto-add.
- **Wait one sync cycle before adding when GitHub's auto-add is on:** delays every new issue for negligible write savings and still requires reasoning about the workflow. Rejected by the owner.
- **Require instructions in `AGENTS.md`:** forces files into user repos and relies on agent compliance. Kept optional.
- **A pard-only Team layer above Projects** (three layers: account → team → Project): it would live only in `state.db`, invisible to agents, github.com and other people, against GitHub being the source of truth; for a solo user it adds a level without a role of its own, since workflow, views and fields already live in the Project. If teams adopt pard, the layer above Projects comes from GitHub (organization, and GitHub Teams if the API proves it). Rejected for now.
- **Keep repositories as a level of navigation, the Project as a filter:** the mixed list that motivated decision 9. Rejected.
- **Allow repositories without a Project:** their issues would have no status, priority or cycle and no place in the navigation. Rejected; decision 2 makes the link required.

## Consequences

- No lost issues from sub-issues, workflow filter edits, or older open issues.
- Bulk adds (e.g. 300 open issues) run as background writes, batched 20 per request (~36 s), never starving user writes ([ADR-0005](0005-optimistic-writes-without-refetch.md)).
- New Projects start with GitHub's "Auto-close issue" on, so setting Done closes the issue.
- Field mappings live in `state.db`; the auto-add switch is gone.
- A repository chosen before this decision with no Project shows in Sources as needing a Project (create or link), until linked.
- `ProjectV2View`, `readme` and `updateProjectV2(readme:)` were confirmed by schema introspection; the live run is pending ([api-proof.md](../api-proof.md#project-views-and-readme)). Views and the readme are read with the Project's layout, so an edit made on github.com shows when the layout is read again.
- `S` and `P` act on the item of the Project whose scope is open, instead of the first chosen Project that holds the issue.

## Amendments

- **2026-12-11:** Replaced GitHub auto-add coverage learning (original decision 7) with unconditional idempotent auto-add (formerly ADR-0017); added "one source for initial status" and removed the post-create GitHub Workflows link in favor of explaining it in Sources.
- **2026-12-12:** Unified new-Project open-issue adds with auto-add (`new-add:<project>:<issue>`), settled queued adds immediately on Project items read, and renumbered from ADR-0013 to ADR-0011.
- **2026-12-15:** Added decision 9, the Project as the scope of navigation in two layers (account → Project). Every chosen repository is linked to a Project, created or existing (decision 2). pard's auto-add is always on (decision 6). Closed issues show in the Project's scope without being added.
