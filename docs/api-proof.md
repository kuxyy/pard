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

## Part 2

Milestone 6. Not done yet. Questions to answer:

- How many points does a page of 100 open issues with `subIssues(first: 50)` and `blockedBy(first: 50)` cost? The engine assumes 2 (`LINKS_PAGE_POINTS`).
- Does the REST Projects items API answer `304` to `If-None-Match`? If so, it could probe a Project for free before the GraphQL read.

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
