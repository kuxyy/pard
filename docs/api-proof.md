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

## Field writes

Milestone 3, slice 1. Done on 2026-12-11 with `scripts/proof/set_item_field.rs` (`cargo run -p engine --example set_item_field`) on the test Project "teste marco 0": the priority of issue #1's item was set to `Urgente`, cleared, and put back to what it was (empty). Status was not touched.

| Question | Answer |
|---|---|
| Does the answer of `updateProjectV2ItemFieldValue` and `clearProjectV2ItemFieldValue` carry everything the cache keeps for the item? | Yes. Asking `projectV2Item { id updatedAt content { id } fieldValues(first: 100) }` with each value type's text and its field's `name` and `dataType`, and keeping the Project's own field types as the REST read does, gives the same item as a REST read of the Project right after: same fields (`Ciclo`, `Prioridade`, `Status`) and the same `updated_at`, after each of the three writes. So the Sender writes the answer to the cache and never reads the item again (ADR-0005 point 3). |
| What does a field write cost? | 1 GraphQL point each, as in the Project proof above. |
| How precise is the item's `updatedAt`? | Whole seconds. Two writes less than a second apart return the same `updatedAt`, so the confirmed answer replaces a stored copy with the same date (the cache's newer-only rule stays for reads). Clearing a field that is already empty does not move it. |
| Does a whole number read the same from both APIs? | REST sends a JSON number and GraphQL a `Float`; both are kept without `.0` (`number_text`). The test Project has no number field now, so this rests on the earlier REST check and the GraphQL schema. |

## Part 2

Milestone 6. Not done yet. Questions to answer:


| Question | Answer |
|---|---|
| Are the REST and GraphQL limits separate? Do the agents (`gh`, MCP) spend the same limit as the app? | — |
| Is a `304` response with ETag or `Last-Modified` free of rate-limit cost? | — |
| Does a check finishing change the PR's `updatedAt`? | — |
| How much does re-reading the `statusCheckRollup` of 50 open PRs cost? | — |
| Does the `created>=` filter on runs return runs whose state changed, or only new ones? | — |
| Can the tail of a job's log be read without downloading the whole zip? | — |
| Does the notifications `X-Poll-Interval` allow refreshing every 60 s? | — |
| Can the repository events API (`/repos/{o}/{r}/events` with ETag) work as a cheap "something changed" probe? How late is it? | — |
| Does the mutation response bring the whole object, with `updatedAt`, so the cache can be updated without a re-fetch? | — |
| How much does reading the `docs/` tree cost, and how much does `createCommitOnBranch` cost and accept per call? | — |
| Can a create (issue, comment) that timed out have created the object? | — |
| How does one GraphQL request with several mutations (aliases) count against the secondary limits? | — |
| Which scopes does the token need besides `repo` and `project` (`workflow`, `notifications`)? | — |
| Do merge, re-run and `workflow_dispatch` work with an OAuth device-flow token? | — |
