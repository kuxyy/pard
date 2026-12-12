# GitHub API proof

What was checked against the real API before designing the sync engine. Every answer here comes from a real call, with a date. A hypothesis without proof goes to the open questions in the [roadmap](roadmap/README.md#open-questions).

## Part 1

Milestone 0. Done on 2026-12-08 against this repository (issues #1 to #3) and a test Project, with `gh api`.

| Question | Answer |
|---|---|
| Can sub-issues be read and written? | Yes, with REST (`/issues/N/sub_issues`) and GraphQL (`subIssues`). |
| Can dependencies be read and written? | Yes, with REST (`/issues/N/dependencies/blocked_by`) and GraphQL (`blockedBy`). |
| Can an iteration field be read and written? | Yes. Create the field, configure the iterations (`updateProjectV2Field`) and write the value on the item (`iterationId`). |
| Does changing a Project field change the issue's date? | No. Only the `updatedAt` of the Project item and of the field value change. |
| Does adding the issue to a Project change the issue's date? | No. |
| Does linking a sub-issue or dependency change the issue's date? | No, and the issue doesn't come back in the `since` list. |
| Can Project items be sorted by date? | No. The only ordering is `POSITION`. |
| Can Project items be filtered by date? | Yes, with `items(query: "updated:>=2026-12-08")`, at day precision only. With a time, the filter returns nothing. |
| How much does reading 100 items with their fields cost? | 1 point out of 5,000 per hour. |

Consequences for the design:

- The issues `since` is not enough. The engine needs the three reads described in [architecture.md](architecture.md#sync).
- Re-reading a whole 2,000-item Project costs about 20 points.
- The token needs the `project` scope in addition to `repo`.

## Milestone 1 checks

Done on 2026-12-10 with `gh api`, `scripts/proof/sign_in.rs`, `scripts/proof/db_matches_site.rs`, `scripts/proof/project-field-change.sh` and `scripts/proof/project-items-paging.sh`. The two proofs write to the test Project and undo the change.

| Question | Answer |
|---|---|
| Does sign-in with the device flow work for the `pard` OAuth App? | Yes (`scripts/proof/sign_in.rs`, run by the owner). Refreshing the token needs no client secret, as the docs say for tokens issued by the device flow. |
| How much does one GraphQL query covering several Projects cost? | Two Projects with `items(first: 10)` and `fieldValues(first: 20)` each: 1 point. With `items(first: 100)` each: 2 points. The cost follows the requested page sizes, not the number of Projects (rule: requests per connection, summed, divided by 100, rounded, minimum 1). |
| Does the REST Projects API exist, with field values? | Yes: `GET /users/{user}/projectsV2/{number}/items?fields[]=<id>…` returns each item with `updated_at` and the values of the requested fields (Status, priority, iteration, parent issue, sub-issue progress). Field ids come from `…/fields`. |
| Does it answer `304`, and is that free? | Yes. The list returns an `ETag`; repeating it with `If-None-Match` answered `304`, and `x-ratelimit-used` stayed at 43 before and after. |
| Does that `ETag` change when only a field value changes? | Yes. After a Status change the old `ETag` answered `200`, and putting the value back gave yet another `ETag`, since the item's `updated_at` moved. |
| Does `items(query: "updated:>=…")` see a change made only to a Project field? | Yes, in GraphQL and in REST (`q=updated:>=…`): the filter follows the item's `updated_at`, which a field change moves while the issue's date stays. The Project's own `updatedAt` moves too. |
| Does a full page notice an item added on a new page behind it? | No. With `per_page=2` and 2 items, adding a third left page 1 answering `304` to its old `ETag`; only its `Link` header gained `rel="next"`. The list is in ascending item id, so a new item always lands last. A `304` carries no `Link` header. |
| How many points does a page of 100 open issues with `subIssues(first: 50)` and `blockedBy(first: 50)` cost? | 2, as the engine assumed (`LINKS_PAGE_POINTS`), measured on this repository's open issues. |
| What do field values look like in the REST items API? | A single select is `{name: {raw}}`, an iteration `{title: {raw}}`, text `{html, raw}`, a number a JSON number and a date `2026-12-31T00:00:00+00:00` (checked with temporary text, number and date fields on the test Project, deleted afterwards). |
| How much does listing what the user can sync cost? | 1 point for 100 repositories (owner, collaborator, organization member) plus the user's Projects and those of up to 20 organizations. |
| After the initial read, does the database match the website? (2026-12-10) | Yes, read-only, for the owner's account (`scripts/proof/db_matches_site.rs`). The engine read `kuxyy/pard` and "teste marco 0" into a fresh data directory through the facade; the proof read the same data through GraphQL on its own and compared: 3 issues (number, title, body, state, labels, `updated_at`), 2 links, 2 Project items (content and 3 field values, `updated_at`). No difference. Not compared: assignees (not stored yet) and links of closed issues (the links Reader reads open issues only). The run spent 4 GraphQL points and 2 REST requests. |
| Does one REST list per repository read every issue's comments, and is it free when nothing changed? (2026-12-11) | Yes, read-only (`scripts/proof/read_comments.rs`). `GET /repos/kuxyy/pard/issues/comments?sort=updated&direction=asc&per_page=100` returned the repository's comment with its issue number (last segment of `issue_url`), oldest update first, with an `ETag`; the same page with `If-None-Match` answered `304` at no cost, and `since` set to the newest comment's `updated_at` returned that comment again (`since` is inclusive). |
| Are pull request comments in that list, and how are they told apart? (2026-12-11) | Yes. Their `issue_url` also ends in `/issues/<n>`, but their `html_url` has `/pull/<n>` (checked on `cli/cli`'s latest 30: 28 issue comments, 2 pull request comments). The adapter leaves them out by `html_url`. A deleted comment is not in the list, so the cache cannot learn about it from this read. |
| Any side effect to know when writing to a Project? | Setting Status to Done runs the Project's built-in workflow, which closes the issue and moves its date. The proof uses Todo and In Progress only. |

## Create and adapt Projects

Milestone 3 pre-work (issue #5, [ADR-0013](adr/0013-project-is-the-home-of-the-workflow.md)). Done on 2026-12-10 with `scripts/proof/project_setup.rs` (`cargo run -p engine --example project_setup`) against a single throwaway Project (`"pard api proof (delete me)"`), `kuxyy/pard`, and test issue `#1`, deleting the throwaway Project at the end.

| Question | Answer |
|---|---|
| Can pard create a Project with its default fields (Status, Priority, Cycle, Estimate), and replace the built-in Status options? | Yes. `createProjectV2(input: { ownerId, title })` creates the Project with 13 built-in fields, including `Status` (`Todo`, `In Progress`, `Done`). `updateProjectV2Field` replaces Status's options with `Backlog`, `Todo`, `In progress`, `In review`, `Done`, `Canceled` in one call (each `ProjectV2SingleSelectFieldOptionInput` requires `name`, `color` and non-null `description`, where `""` is accepted). `createProjectV2Field` creates `Priority` (`SINGLE_SELECT`, 4 options), `Cycle` (`ITERATION`, with `iterationConfiguration: { startDate, duration: 14, iterations }` in the same call — no follow-up update needed), and `Estimate` (`NUMBER`). |
| Can a Project be linked to and unlinked from a repository? | Yes. `linkProjectV2ToRepository` and `unlinkProjectV2FromRepository` take `{ projectId, repositoryId }` and return `{ repository { id nameWithOwner } }`. `ProjectV2.repositories` showed `kuxyy/pard` after linking and `[]` after unlinking. (`createProjectV2` also accepts an optional `repositoryId`.) |
| Can pard add a field and an option to an existing Project? | Yes. `createProjectV2Field` adds a new field (`Area`, `TEXT`) to an existing Project. `updateProjectV2Field` replaces the whole `singleSelectOptions` list: passing existing options with their `id` alongside the new option (`None`, without `id`) kept all existing option IDs unchanged and preserved the test item's existing `Priority = High` value. |
| Can pard add an issue to a Project and set Status, Priority, Cycle and Estimate? | Yes. `addProjectV2ItemById(input: { projectId, contentId })` adds the issue and returns `{ item { id type updatedAt } }`. Four `updateProjectV2ItemFieldValue` calls set Status (`singleSelectOptionId`), Priority (`singleSelectOptionId`), Cycle (`iterationId`) and Estimate (`number`), each returning `{ projectV2Item { id updatedAt } }`. Reading `fieldValues` back confirmed all four values. |
| Can GitHub's built-in Project workflows be read and turned on through the API? | Read: yes, via `ProjectV2.workflows` (`id`, `name`, `number`, `enabled`, `createdAt`, `updatedAt`). A new Project starts with 6 workflows already enabled: `Item closed`, `Pull request merged`, `Auto-close issue`, `Auto-add sub-issues to project`, `Pull request linked to issue`, `Item added to project` — not `Auto-add to project` (auto-adding new issues from a repository). Turn on or configure: **no mutation exists**; schema introspection of `Mutation` finds only `deleteProjectV2Workflow`. |
| Does the token pard signs in with have permission for all of this? | `pard` uses an OAuth App (`crates/engine/src/github/real/auth.rs`), not a GitHub App, and already requests `repo project read:org`. In GitHub OAuth Apps, `project` grants full read and write on Projects v2 (unlike `read:project`), and `repo` covers linking repositories and reading issues, so no new scope or re-authorization is expected. The proof ran with a `gh` OAuth token (`x-oauth-scopes: gist, project, read:org, repo, user, workflow`); a `pard`-issued token was not tested directly, and a missing-scope error was not triggered. |
| What is the `rateLimit { cost }` of each call, and do field creations count as content-generating for secondary limits? | `rateLimit` is only on `Query`, not `Mutation` (requesting it on a mutation fails with `Field 'rateLimit' doesn't exist on type 'Mutation'`). Measured from `rateLimit { cost }` on queries and the `x-ratelimit-used` header (`x-ratelimit-resource: graphql`) on mutations, every query and every mutation in the proof cost **1 primary GraphQL point** (15 mutations total: `createProjectV2`, 4× `createProjectV2Field`, 2× `updateProjectV2Field`, `linkProjectV2ToRepository`, `unlinkProjectV2FromRepository`, `addProjectV2ItemById`, 4× `updateProjectV2ItemFieldValue`, `deleteProjectV2`). All 15 mutations back-to-back in ~12 s returned `200 OK` with no `retry-after`. Because GitHub does not expose secondary-limit counters in headers, a single run cannot distinguish whether `createProjectV2Field` counts toward the 80/min content-creation cap vs only the 5-points-per-mutation (900 points/min) secondary limit without provoking a `403`. |

Consequences for milestone 3:

- Creating a default pard Project takes 5 mutations (1 `createProjectV2`, 1 `updateProjectV2Field` for Status, 3 `createProjectV2Field` for Priority, Cycle and Estimate) plus 1 `linkProjectV2ToRepository` per extra repository — 6 primary GraphQL points for a single-repo setup (or 5 if `repositoryId` is passed to `createProjectV2`).
- Adapting an existing single-select field must always pass existing option `id`s back in `updateProjectV2Field` so existing item values are not cleared.
- Because `Auto-add to project` cannot be enabled through the API, an issue created outside pard does not reach the Project by itself: pard adds new issues on sync, except from repositories GitHub's own auto-add covers ([ADR-0013](adr/0013-project-is-the-home-of-the-workflow.md), decisions 6 and 7). New Projects also start with `Auto-close issue` on, so setting Status to `Done` closes the issue unless the user turns that workflow off on github.com.
- `copyProjectV2` exists in the schema (`{ projectId, ownerId, title, includeDraftIssues }`) but was not called to keep the proof to one throwaway Project. Read in GitHub's docs, not tested: a copy, or a Project made from a template, keeps the configured workflows except auto-add. Since a new Project already starts with six workflows on, copying a template adds nothing pard needs.
- A second check on 2026-12-10 confirmed it independently: introspection finds no workflow mutation besides `deleteProjectV2Workflow`, no create, update or copy input carries workflow settings, the REST API has no workflow endpoint (`GET users/{login}/projectsV2/{n}/workflows` is 404), and GitHub's docs describe turning workflows on only in the web UI.

### Status replaced, and what "Item added to project" does then

Milestone 3, slice 5. Done on 2026-12-11 with `scripts/proof/project_workflow.rs` (`cargo run -p engine --example project_workflow`) on two throwaway Projects linked to `kuxyy/pard`, test issues #1 to #3 added only to them, both deleted at the end. Each run added #3 first and waited for its status (the control), replaced Status's options, added #1 and #2, and polled their Status every 4 s for 20 s.

| Question | Answer |
|---|---|
| After pard replaces Status's options, does "Item added to project" still set a status, and which? | **It depends on the ids.** Replaced **without** ids (`Backlog`, `Todo`, `In progress`, `In review`, `Done`, `Canceled` all new), GitHub turns off the five workflows that name an option (`Item added to project`, `Item closed`, `Pull request merged`, `Auto-close issue`, `Pull request linked to issue`; only `Auto-add sub-issues` stays on), the control item's `Todo` is cleared, and #1 and #2 got no status in 20 s. Replaced **keeping the ids** of `Todo`, `In Progress` (renamed `In progress`) and `Done`, all six workflows stay on, the control keeps `Todo`, and #1 and #2 got `Todo` within about 4 s. |

Consequences: pard replaces Status keeping the three built-in ids, so the workflow keeps setting `Todo` on every add and pard sets no status itself. `Auto-close issue` stays on too (setting `Done` closes the issue), as ADR-0013 already says.

### The real adapter's Project writes

Done on 2026-12-11 with `scripts/proof/project_create.rs` (`cargo run -p engine --example project_create`) through `RealGithub`, on one throwaway Project linked to `kuxyy/pard`, deleted at the end.

| Question | Answer |
|---|---|
| Does `createProjectV2` with `repositoryId` answer what the cache stores? | Yes: the Project's id, title, `url` (`https://github.com/users/<login>/projects/<n>`), its one field `Status` with options and its linked repository. 2 points: the owner and repository ids (a query), then the mutation. |
| Can a create whose answer was lost be found? | Yes, at once: `viewer.projectsV2(first: 20, orderBy: { field: CREATED_AT, direction: DESC })` showed it, matched by exact title and `createdAt` since a minute before the send; another title found nothing. |
| Do `updateProjectV2Field` and `createProjectV2Field` answer the field as GitHub keeps it? | Yes. Status kept the three ids sent back; Priority came with its four option ids; Cycle with three iterations of 14 days from this week's Monday (2026-12-07, 2026-12-21, 2027-01-04); Estimate as a `NUMBER` field. Each answer equals the field read back afterwards, so a confirmation writes the cache without a read. |
| What does a second field with a taken name do? | Refused: `Name has already been taken`. A lost field create is therefore looked up by name before it is sent again. |
| Linking a repository the Project already has? | Answers the repository, no error. pard still skips it when the cache shows the link. |

### Auto-add

Milestone 3, slice 6 (ADR-0013 decisions 6 and 7). Done on 2026-12-11 (00:54 to 01:13 UTC on the 12th) with `scripts/proof/auto_add.rs` (`cargo run -p engine --example auto_add`) on the test Project "teste marco 0", where the owner turned "Auto-add to project" on by hand (filter `is:issue` on `kuxyy/pard`). The proof created a test issue (#11), polled the Project's REST items every 2 s, then removed the item and deleted the issue; the workflow edits were made by the owner on github.com and read back with `ProjectV2.workflows`.

| Question | Answer |
|---|---|
| Does the Project read bring the workflows? | Yes: `workflows(first: 20) { nodes { id name enabled createdAt updatedAt } }` in the layout query, no extra point. "Auto-add to project" read `enabled: true`, `createdAt` = `updatedAt` = `2026-12-12T00:54:20Z`. |
| Who shows as the creator of an item GitHub's auto-add made? | The REST item (`GET users/{login}/projectsV2/{n}/items`) has `creator` and `created_at`: `creator.login` is `github-project-automation[bot]`, `type` `Bot`. In GraphQL the item's `creator` is `github-project-automation` (`__typename` `Bot`). pard reads the REST page it already reads, so knowing who added an item costs nothing. |
| How fast? | The issue was created at 00:56:54Z and its item at 00:56:57Z, visible in the REST items 4.9 s after the issue was sent; "Item added to project" set `Todo` on it. One 25 s cycle is enough room. |
| Can a sub-issue be told apart from the item? | Not from the item: its issue `content` has no `parent_issue_url` key. pard uses the sub-issue links it already reads (`issue_link`). |
| Does editing the workflow change `updatedAt`? | **No** for an edit of its filter (`is:issue` to `is:issue is:open`): `updatedAt` stayed `00:54:20Z`, read 3 times over 45 s. **Yes** for turning it off and on (about 01:12 UTC): `enabled` read `false` while off, then `true` with `updatedAt` `2026-12-12T01:12:11Z`; `id` (`PWF_lAHOBnx0ls4BvHsFzgg-mlA`) and `createdAt` did not change. |

Consequences: a change to the workflow's filter is not observable, and sub-issues come through the same bot, so learning what GitHub's auto-add covers from the items' creator would drop issues for good. [ADR-0017](adr/0017-auto-add-does-not-depend-on-githubs.md) has pard ignore GitHub's auto-add instead: it adds every missing open issue at once, and an add GitHub already made settles pard's. The creator and `created_at` of items are not read. The layout, with its workflows, is still read again on the links' interval (10 min focused, 1 h in the background), for "Item added to project".

### Who set an item's Status

Owner's question of 2026-12-11: can pard tell the Status that "Item added to project" set from a status a person, an agent or another workflow set? Done on 2026-12-12 (02:29 UTC) with `scripts/proof/item_added_status.rs` (`cargo run -p engine --example item_added_status`), run twice on "teste marco 0" with "Auto-add to project" and "Item added to project" on. Each run created a test issue (#12, then #13), let GitHub's auto-add add it, read the item's field values, set Status to `In Progress` with the owner's token, read again, then removed the item and deleted the issue. Nothing is left but the gap in the issue numbers.

| Question | Answer |
|---|---|
| Does the value "Item added to project" sets show who set it? | Yes, in GraphQL: `ProjectV2ItemFieldSingleSelectValue` has `creator`, `createdAt` and `updatedAt`. The item was created at 02:29:41Z by `github-project-automation` (`Bot`); its Status value `Todo` read `creator` `github-project-automation`, `createdAt` = `updatedAt` = 02:29:43Z, 2 s after the item. The REST item (`GET users/{login}/projectsV2/{n}/items/{id}?fields=<field database id>`) gives the value (`id`, `name`) but no creator or dates for it. |
| After a person changes it? | The value keeps `creator` `github-project-automation` and its `createdAt`; only `updatedAt` moves (02:29:46Z after the owner's token set `In Progress`). `creator` is who first set the field on the item, not who set the current option. |
| Can it be told apart from other workflows' values? | Not by `creator`: every built-in workflow ("Item closed", "Item reopened", "Pull request merged") writes through the same bot, and a later change by anyone keeps the first creator. What GitHub shows is narrower: a value whose `creator` is the bot, with `createdAt` = `updatedAt` within seconds of the item's `createdAt`, was set when the item was added and never changed since. A value set later on an empty field by another workflow shows the bot too, with a later `createdAt`. |
| What does reading it cost? | `fieldValues` is in the GraphQL item read; pard's Project items Reader uses REST, which does not carry it, so this would need a GraphQL read of the items, whose cost this proof did not measure. |

Consequences: pard cannot learn from `creator` alone that the current Status came from "Item added to project"; only "set by the bot when the item was added and never changed" can be recognized, and only through GraphQL. The owner's rule (2026-12-11) needs neither: while that workflow is on, pard learns its status from the first read of the items pard itself added, which no one else has had time to change (architecture.md › Auto-add).

### Project probe

Milestone 3, after the auto-add review (finding C3). Done on 2026-12-12 (02:00 to 02:18 UTC) with `scripts/proof/project_probe.rs` (`cargo run -p engine --example project_probe`), run three times on throwaway Projects linked to `kuxyy/pard` whose six built-in workflows the proof deleted first, so no workflow wrote a field on its own. Test issues #1 and #2 were added, #1's item got Status `In Progress` (never `Done`), #1's title and body were edited and put back, #2 was closed and reopened, and #2's item was removed. After each change the proof polled `ProjectV2.updatedAt` every 2 s for up to 16 s, then asked REST `GET users/kuxyy/projectsV2/{n}` with the `ETag` from before. Each run put #1 and #2 back (checked by a final read) and deleted the throwaway Project.

| Question | Answer |
|---|---|
| Does `ProjectV2.updatedAt` move when an item is added or removed? | Yes, at once (the next read, under a second). |
| When an item's field changes? | Yes, at once. |
| When the item's issue is edited (title or body), closed or reopened? | Yes, within 2 s, in all three runs: the issue's change moves its item's `updatedAt` about a second later ([issue writes](#issue-writes)), and the Project's with it. Putting a text back moves it again. |
| Does REST `GET users/{login}/projectsV2/{n}` (the Project, not its items) answer an `ETag` that follows those changes? | Yes. Its body carries `updated_at`, equal to GraphQL's `updatedAt`, and after every change above the old `ETag` answered `200` with a new one. Once, right after a close, REST's `updated_at` was a second behind GraphQL's; the next read caught up. |
| Is its `304` free? | Yes. Three `If-None-Match` requests answered `304` and `GET /rate_limit`'s `core.used` did not move (40 → 40); one request without it cost 1 (40 → 41). Through `RealGithub::probe_project`: the first call cost 1 GraphQL point (finding the Project) and 1 REST request, the same call with its `ETag` answered `NotModified` for nothing, and after the changes `200` for 1 request. |

Consequences: the Project items Reader asks this probe before reading the items whenever it cannot keep the items page's `ETag` (the first read, or a read that spanned pages), so a Project of any size costs a free `304` per read while nothing changed, and one request plus its pages when something did. GraphQL `ProjectV2.updatedAt` would say the same for 1 point a read (144 an hour per Project while focused); per-page `ETag`s would still read every page of a Project whose day's items are an exact multiple of 100. Not tried: label, assignee or milestone changes on an item's issue, and changes to the Project's own fields; the issues Reader brings an issue's fields for chosen repositories, and the layout is found again on the links' interval, whatever the probe says.

## Issue writes

Milestone 3 pre-work ([ADR-0005](adr/0005-optimistic-writes-without-refetch.md), [ADR-0008](adr/0008-engine-facade-and-replica.md)). Done on 2026-12-11 with `scripts/proof/issue_writes.rs` (`cargo run -p engine --example issue_writes`), run twice, against test issues #1 and #3 of `kuxyy/pard` and the test Project "teste marco 0". #3 is the test issue outside the Project, so closing it does not run the Project's "Item closed" workflow. Each run created two issues (#6 to #9) and deleted them at the end with `deleteIssue` (the owner is an admin of the repository; a deleted issue answers `410 Gone` and leaves a gap in the numbers). Everything was undone, and a final read checked it: #1 to #3 have the same title, body, state, labels and assignees, no comment of the proof is left on #1, and the Project has the same 2 items with the same field values. What can't be undone: the issues' `updatedAt` and timeline (edit history, closed and reopened events), #3's `stateReason` is now `REOPENED`, and #1's Project item `updatedAt` moved.

Each cost below is the change in `used` read from `GET /rate_limit` right before and right after the call. That endpoint is free on the primary limit.

| Question | Answer |
|---|---|
| Edit title and body: does the response carry what the cache stores? | Yes, both ways. GraphQL `updateIssue(input: { id, title, body }) { issue { … } }` returns every column of the `issue` table when asked for `id number title body state updatedAt repository { nameWithOwner } labels(first: 20) { nodes { name color } } assignees(first: 20) { nodes { login avatarUrl } }`. REST `PATCH /repos/{o}/{r}/issues/{n}` returns the full issue (`node_id`, `number`, `title`, `body`, `state`, `labels[].name/color`, `assignees[].login/avatar_url`, `updated_at`, `repository_url`), with nothing to ask for. In both, the `updatedAt` in the response is the one a read right after returns. |
| Close and reopen? | Same as an edit. `closeIssue(input: { issueId, stateReason })` and `reopenIssue(input: { issueId })` return the issue with every cached field, and so does REST `PATCH` with `state` (and `state_reason`). After a reopen, `stateReason` is `REOPENED`. Not tried on purpose: closing an issue that is in a Project whose "Item closed" workflow is on. That workflow then sets the item's Status on GitHub's side, and the close's response can't show it. |
| Create: does the response carry everything, and can `createIssue` put the issue in a Project? | `createIssue` and REST `POST /repos/{o}/{r}/issues` return every cached field. `createIssue` accepts `projectV2Ids` (and also `projectIds`, `labelIds`, `assigneeIds`, `parentIssueId`, `issueFields` and a preview `statusId`), but it adds the item **after** answering. The response's `projectItems` was empty in both runs. The item showed up 3 s later, with Status `Todo` set by the Project's "Item added to project" workflow. `addProjectV2ItemById` is synchronous: it returns the item with `updatedAt`, plus `fieldValues` and `content { updatedAt }` when asked for them. Adding an issue to a Project did not move the issue's `updatedAt`. |
| Set Status and priority: does `updateProjectV2ItemFieldValue` return the field values? | Its payload is only `projectV2Item`, but that is the whole item. Asking for `projectV2Item { id updatedAt fieldValues(first: 20) { … field { … on ProjectV2FieldCommon { name } } } }` returned every field value already updated (`{"Prioridade": "Urgente", "Status": "In Progress"}`). Its `updatedAt` matched a read 3 s later. Two `updateProjectV2ItemFieldValue` calls under aliases in one request both applied. |
| Comments: add, edit, delete? | `addComment(input: { subjectId, body })` returns `commentEdge { node { id databaseId body createdAt updatedAt author { login avatarUrl } issue { id } } }`. It also returns `subject { … on Issue { updatedAt } }`, the issue's new `updatedAt`, which a comment moves. `updateIssueComment` returns the comment with `updatedAt` and `lastEditedAt`, and does not move the issue's `updatedAt`. `deleteIssueComment` returns only `clientMutationId`, yet it moves the issue's `updatedAt` and its Project item's. REST `POST` and `PATCH …/issues/comments/{id}` return the comment (`node_id`, `body`, `user.login`, `created_at`, `updated_at`, `issue_url`) but not the issue. `DELETE` answers `204` with no body. |
| Does an issue write move its Project item's `updatedAt`? | Yes, for an edit of title or body and for a comment delete. It moved about a second after the write, so the write's response does not show it. Adding or editing a comment did not move it. The item's field values stay the same. |
| What does each write cost? | **1 primary point each**: 1 GraphQL point for every mutation (`updateIssue`, `closeIssue`, `reopenIssue`, `createIssue`, `addComment`, `updateIssueComment`, `deleteIssueComment`, `addProjectV2ItemById`, `updateProjectV2ItemFieldValue`, `deleteProjectV2Item`, `deleteIssue`), and 1 REST request for every `PATCH`, `POST` and `DELETE`. Two aliased `updateProjectV2ItemFieldValue` in one request cost **1** point in total, in both runs. |
| Are the REST and GraphQL limits separate? | Yes. Every REST write moved only `core` and every GraphQL mutation moved only `graphql` (one exception: `core` +1 during one GraphQL call, which matches another client's REST request in that second). GitHub's [REST](https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api) and [GraphQL](https://docs.github.com/en/graphql/overview/rate-limits-and-query-limits-for-the-graphql-api) rate-limit pages both say the other API "has a separate primary rate limit". |
| Is `x-ratelimit-used` steady from call to call? | Not for GraphQL. Answers alternated between two counters with `x-ratelimit-reset` one second apart (run 2: `used` 29, 17, 30, … 52 on one, 16 to 23 on the other). Only queries landed on the second counter, never a mutation, and `GET /rate_limit` showed only the first, so those queries looked free. REST `core` stayed steady. |
| Can a create that timed out have created the object? | **Yes, observed.** A REST comment `POST` cut by a 250 ms client timeout, with no answer received, had created the comment: a list of the issue's comments 2 s later found it by its text (both runs). GitHub has no idempotency key. The same `clientMutationId` sent twice to `addComment` created **two** comments: it is only echoed back. The docs list no deduplication either. On a timeout on its own side (over 10 s), GitHub answers `502` or `504` and says nothing about whether the request was carried out. |
| How soon can a lookup find a create? | Not at once. The REST list `GET /repos/{o}/{r}/issues?creator={me}&state=all&sort=created&direction=desc` did not show a new issue right after its create answered: in run 1 it missed it at 0 s, in run 2 it showed it at 4 s (missed at 0 s and 2 s). The issue's comments list showed the timed-out comment at the first try, 2 s later. The search API missed a new issue right after its create and found it about 5 s later. It also spends the separate `search` limit (30 per minute). |

Consequences for milestone 3:

- **No re-fetch is needed for any of these writes.** Each mutation's response, with the selections above, carries every column of `issue` or `project_item`, and its `updatedAt` is the one the next read brings, so [ADR-0005](adr/0005-optimistic-writes-without-refetch.md) point 6 holds. The one write with nothing in its response is a delete (`deleteIssueComment`, REST `DELETE`). Its confirmation needs nothing written back, but the issue's `updatedAt` moves, so the next issues read brings the issue back once. That is part of a read the Reader does anyway, not an extra request.
- **The Sender should write issues through GraphQL.** It costs the same as REST (1 point), and one adapter then serves issues, Projects and comments. `addComment`'s `subject { updatedAt }` keeps the cached issue current, which REST's comment `POST` can't. `updateProjectV2ItemFieldValue` with `fieldValues` gives the whole `fields` map, so the Replica replaces the row from the response.
- **Creating an issue into a Project (ADR-0013 decision 5) takes three requests and 3 points:** `createIssue` without `projectV2Ids`, then `addProjectV2ItemById` (synchronous, returns the item), then Status and priority as two aliased `updateProjectV2ItemFieldValue` in one request. The calls can't be fewer: each one needs an id the previous one returns. `projectV2Ids` adds the item a few seconds after the response, so the Replica would have nothing to confirm. Risk: the Project's "Item added to project" workflow sets `Todo` on its own. In these runs it never overwrote the Status pard set right after the add, but its timing is GitHub's.
- **An issue edit moves its Project item's `updatedAt` about a second later.** The Project's REST `ETag` then changes, so the next Project items read is a `200` (1 request) with unchanged values. The Replica should emit no event when an upsert brings a newer `updatedAt` with the same values, or accept one event that changes nothing on screen.
- **A create that timed out is `unknown`, never resent blindly** ([ADR-0008](adr/0008-engine-facade-and-replica.md) decision 3). Proposed for the Sender (the owner decides):
  - A failure before the request left (`reqwest`'s `is_connect()`, DNS) goes back to `pending` and is sent again.
  - A client timeout, a dropped connection after sending, or a `502` or `504` marks the entry `unknown`. A `4xx` rejects it.
  - The "one cheap read" for an `unknown` entry waits about 5 s, then lists the newest issues by the viewer (1 REST request) or the issue's comments with `since` set a minute before the send. It matches the exact title and body, or the exact comment body, created after the send. If it doesn't match, it reads once more about 30 s later before going back to `pending`. The search API is not used: it lags and spends its own limit.
  - Decided by the owner on 2026-12-11: match by exact text, with no marker in bodies ([decision log](adr/README.md#decision-log)).
- **The Budget should not trust one GraphQL `x-ratelimit-used` reading.** Readings alternate between two counters, so the latest one can be lower than the one before. Keeping the highest `used` (lowest `remaining`) per `reset` window would avoid relaxing the pacing by mistake.

## Field writes

Milestone 3, slice 1. Done on 2026-12-11 with `scripts/proof/set_item_field.rs` (`cargo run -p engine --example set_item_field`) on the test Project "teste marco 0": the priority of issue #1's item was set to `Urgente`, cleared, and put back to what it was (empty). Status was not touched.

| Question | Answer |
|---|---|
| Does the answer of `updateProjectV2ItemFieldValue` and `clearProjectV2ItemFieldValue` carry everything the cache keeps for the item? | Yes. Asking `projectV2Item { id updatedAt content { id } fieldValues(first: 100) }` with each value type's text and its field's `name` and `dataType`, and keeping the Project's own field types as the REST read does, gives the same item as a REST read of the Project right after: same fields (`Ciclo`, `Prioridade`, `Status`) and the same `updated_at`, after each of the three writes. So the Sender writes the answer to the cache and never reads the item again (ADR-0005 point 3). |
| What does a field write cost? | 1 GraphQL point each, as in the Project proof above. |
| How precise is the item's `updatedAt`? | Whole seconds. Two writes less than a second apart return the same `updatedAt`, so the confirmed answer replaces a stored copy with the same date (the cache's newer-only rule stays for reads). Clearing a field that is already empty does not move it. |
| Does a whole number read the same from both APIs? | REST sends a JSON number and GraphQL a `Float`; both are kept without `.0` (`number_text`). The test Project has no number field now, so this rests on the earlier REST check and the GraphQL schema. |

## Issue writes through the adapter

Milestone 3, slice 3. Done on 2026-12-11 with `scripts/proof/issue_edit_create.rs` (`cargo run -p engine --example issue_edit_create`), through the real adapter: #1's title and body edited, #3 closed and reopened, one issue created (#10), added to the test Project with Status `In Progress` and priority `Urgente`, then looked up. Everything was undone: #1 and #3 read as before, and #10 left the Project and was deleted with `deleteIssue`.

| Question | Answer |
|---|---|
| Do the adapter's answers equal a REST read? | Yes, for each edit (one text at a time), the close, the reopen and the create: title, body, state and `updated_at` match `GET /repos/kuxyy/pard/issues/{n}` at the first read. |
| What does each cost? | 1 GraphQL point per mutation. The first create also reads the repository's id (1 point), kept for later creates. A lookup is 1 REST request. |
| Is `addProjectV2ItemById` safe to send twice? | Yes: a second add of the same issue answered the same item. The Sender treats it as idempotent. |
| Does the lookup find a create? | Yes, by exact title and body, author and `since`: found at its first try, about 8 s after the send in this run (the earlier proof found it at 4 s, missed it at 0 s and 2 s). The same query with another title found nothing. |

## Comment writes

Milestone 3, slice 4. Done on 2026-12-11 with `scripts/proof/comment_writes.rs` (`cargo run -p engine --example comment_writes`), run twice, through the real adapter on test issue #1 of `kuxyy/pard`: post a comment, look it up as the Sender does after a lost answer, edit it, delete it, delete it again. Each run deleted what it posted; no comment of the proof is left on #1.

| Question | Answer |
|---|---|
| Does `addComment`'s answer carry everything the cache keeps? | Yes. `commentEdge { node { id databaseId body createdAt updatedAt author { login avatarUrl } issue { number repository { nameWithOwner } } } }` gives every column of `comment`, and `subject { … on Issue { id updatedAt } }` the issue's new `updatedAt` (the comment's `createdAt` to the second). |
| Does the lookup find a posted comment, as the one GitHub answered? | Yes. The REST list of the issue's comments with `since` a minute before the send, filtered by the viewer and the exact body, found it with the answer's `node_id` and `updated_at`, so the comments Reader's next read brings it with no event. The comment's `createdAt` was 4 s after this computer's send time in one run: the minute of slack covers clocks a few seconds apart. |
| Is the avatar URL the same from both APIs? | No. GraphQL's `avatarUrl` adds a `u=` parameter (`…/u/108819606?u=…&v=4`) that REST's `avatar_url` lacks (`…/u/108819606?v=4`). Both show the same picture. The cache keeps the answer's until the comment changes, since a read with the same `updated_at` writes nothing. |
| Edit? | `updateIssueComment` returns the comment with the new `updatedAt`, the one the next list read returns. |
| Delete twice? | The first `deleteIssueComment` answers only `clientMutationId`, and the list no longer has the comment. The second answers a `NOT_FOUND` error, which the adapter maps to `NotFound` and the Sender takes as done. |
| Cost? | 1 GraphQL point per write, as in the issue writes above; the lookup is 1 REST request. |

## Aliased mutations (batching)

Milestone 3 ([ADR-0011](adr/0011-budget-covers-secondary-limits.md) decision 5). Done on 2026-12-11 with `scripts/proof/aliased_mutations.rs` (`cargo run -p engine --example aliased_mutations`), run twice against a throwaway Project linked to `kuxyy/pard` and test issues #1, #2 and #3 (Status toggled between `Todo` and `In Progress` only; never `Done`). Each run removed all 3 items and deleted the throwaway Project at the end (`throwaway Project still present: false`).

| Question | Answer |
|---|---|
| How many primary GraphQL points does one request with several aliased mutations cost? | **1 point** per request, regardless of alias count (measured via `x-ratelimit-used` and `GET /rate_limit` on batches of 3 `addProjectV2ItemById`, 3 `deleteProjectV2Item`, 5 mixed with partial failures, and 10, 20, 25 and 50 `updateProjectV2ItemFieldValue`). |
| How does an aliased batch count against secondary limits (5 points/request and 80/min / 500/h content limit)? | **Per HTTP request, not per alias.** GitHub's [GraphQL rate-limit docs](https://docs.github.com/en/graphql/overview/rate-limits-and-query-limits-for-the-graphql-api) charge 5 secondary points per "GraphQL request with mutations" (2,000 points/min) and cap "content-generating requests" at 80/min and 500/h. In run 2, 5 sequential requests of 20 aliased `updateProjectV2ItemFieldValue` each (**100 mutations in 14.7 s**) all answered `200 OK` with no `403`/`429` and no `retry-after`. |
| What is the largest batch GitHub accepts (with the full `ITEM_FRAGMENTS` selection)? | **~36 aliases** before GitHub's per-query resource budget stops execution. Measured latencies: 3 aliases = 575–792 ms (3/3 OK), 10 = 1,371 ms (10/10 OK), 20 = 2,097–2,958 ms across 5 runs (20/20 OK), 25 = 3,292 ms (25/25 OK), 50 = 4,173 ms (**failed at alias 37**: `m0..m35` succeeded, `m36` failed mid-field-resolution and `m37..m49` returned `null` with `type: "RESOURCE_LIMITS_EXCEEDED"`). The Sender caps batches at **20** aliases (~2.4 s, ~45% margin below the observed ceiling). |
| Does one bad alias fail the whole request, and how does the response report it? | **No.** A 5-alias batch with 2 invalid node IDs (`I_nonexistent_id` on `addProjectV2ItemById` and `PVTI_nonexistent_id` on `updateProjectV2ItemFieldValue`) answered `200 OK`: the 3 valid aliases applied and returned their items in `data.m0`, `data.m2`, `data.m4`; the 2 invalid aliases returned `data.m1: null` and `data.m3: null`, with `errors` carrying `path: ["m1"]` and `path: ["m3"]`, `type: "NOT_FOUND"`, and `message`. Deep field errors (as seen on `m36` above) still have the alias name as `path[0]`. |

Consequences for milestone 3:

- Batching 20 `addProjectV2ItemById` or `updateProjectV2ItemFieldValue` mutations per GraphQL request turns a 300-issue bulk add from 300 requests (> 1 h under ADR-0011's 250/h share) into **15 requests** (~36 s, 15 primary points, 15 content-generating requests — well inside ADR-0011's 40/min and 250/h shares).
- The Budget counts **1 write per batched HTTP request** (and 1 primary GraphQL point), matching how GitHub counts both primary and secondary limits.
- Partial failures are settled per alias using `errors[].path[0]`: valid aliases confirm and bad aliases reject (or retry on `RESOURCE_LIMITS_EXCEEDED` / `RATE_LIMITED`) independently.

### REST vs GraphQL for bulk Project writes

Checked against GitHub's [REST Projects v2 items docs](https://docs.github.com/en/rest/projects/items) and [REST](https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api) / [GraphQL](https://docs.github.com/en/graphql/overview/rate-limits-and-query-limits-for-the-graphql-api) rate-limit docs on 2026-12-11.

REST has equivalents for both operations, under `/users/{username}/projectsV2/{project_number}/items` (and `/orgs/{org}/...`):
- **Add item:** `POST .../items` with `{ "type": "Issue", "id": <database_id> }` (or `owner`/`repo`/`number`). Accepts **one item per HTTP request** (no bulk/array endpoint).
- **Set field values:** `PATCH .../items/{item_id}` with `{ "fields": [{ "id": <field_id>, "value": <option_id|value|null> }] }`. Can update multiple fields on **one** item per request, but cannot batch across items.

Adding **300 issues** to a Project, side by side:

| Dimension | REST (`POST .../items`, 1/req) | GraphQL unbatched (1/req) | GraphQL aliased batch (20/req) |
|---|---|---|---|
| HTTP requests | 300 | 300 | **15** |
| Primary limit (separate 5,000/h buckets) | 300 `core` requests (6%) | 300 `graphql` points (6%) | **15 `graphql` points (0.3%)** |
| Secondary points/min (5 pts/write; separate buckets) | 1,500 / 900 (exceeds cap) | 1,500 / 2,000 (75%) | **75 / 2,000 (3.75%)** |
| Shared content limit (80/min, 500/h across REST + GraphQL + web) | 300 requests | 300 requests | **15 requests** |
| Time under ADR-0011 half share (40/min, 250/h) | **> 60 min** | **> 60 min** | **~36 s** (measured ~2.4 s × 15) |

**Fastest path for 300 issues:** **GraphQL with aliased batching (20 per request)** is ~100× faster than REST under ADR-0011 (~36 s vs > 1 h). Because GitHub's 80/min and 500/h content-generating limit is shared across REST, GraphQL and the website, moving writes to REST neither avoids that cap nor adds batching, and REST's per-minute secondary budget is also tighter (900 points/min vs GraphQL's 2,000 points/min, at 5 points per write either way). REST `PATCH .../items/{item_id}` only matches GraphQL when updating multiple fields of a single item in one request; across multiple items, GraphQL aliases win on every limit.

## Part 2

Milestone 6. Not done yet. Questions to answer:


| Question | Answer |
|---|---|
| Are the REST and GraphQL limits separate? Do the agents (`gh`, MCP) spend the same limit as the app? | Separate: yes, measured ([issue writes](#issue-writes)). Agents: per GitHub's docs, yes. Requests from every OAuth app a user authorized count toward that user's limit; not isolated by a proof. |
| Is a `304` response with ETag or `Last-Modified` free of rate-limit cost? | — |
| Does a check finishing change the PR's `updatedAt`? | — |
| How much does re-reading the `statusCheckRollup` of 50 open PRs cost? | — |
| Does the `created>=` filter on runs return runs whose state changed, or only new ones? | — |
| Can the tail of a job's log be read without downloading the whole zip? | — |
| Does the notifications `X-Poll-Interval` allow refreshing every 60 s? | — |
| Can the repository events API (`/repos/{o}/{r}/events` with ETag) work as a cheap "something changed" probe? How late is it? | — |
| Does the mutation response bring the whole object, with `updatedAt`, so the cache can be updated without a re-fetch? | For issues, comments and Project items: yes, with the right selection, and the `updatedAt` matches the next read ([issue writes](#issue-writes)). Deletes return nothing. PRs and documents not checked yet. |
| How much does reading the `docs/` tree cost, and how much does `createCommitOnBranch` cost and accept per call? | — |
| Can a create (issue, comment) that timed out have created the object? | Yes, observed for a comment cut by a client timeout. GitHub has no idempotency key, and `clientMutationId` does not deduplicate ([issue writes](#issue-writes)). |
| How does one GraphQL request with several mutations (aliases) count against the secondary limits? | **1 primary point and 1 content-generating request** (5 secondary points) per HTTP request, not per alias ([aliased mutations](#aliased-mutations), 2026-12-11). 5 requests × 20 aliased `updateProjectV2ItemFieldValue` (100 mutations in 14.7 s) all answered `200 OK`. Batches hit `RESOURCE_LIMITS_EXCEEDED` around 36 aliases (at 50); 20 is safe (~2.4 s). Partial failures answer `200 OK` with per-alias `data.<alias>: null` and `errors[].path[0]` naming the failed alias. |
| Which scopes does the token need besides `repo` and `project` (`workflow`, `notifications`)? | — |
| Do merge, re-run and `workflow_dispatch` work with an OAuth device-flow token? | — |
