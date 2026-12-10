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
