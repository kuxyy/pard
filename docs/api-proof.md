# GitHub API proof

What was checked against the real API before designing the sync engine. Every answer here comes from a real call, with a date. A hypothesis without proof goes to the open questions in the [roadmap](roadmap/README.md#open-questions).

Proofs about setting up GitHub Projects were removed on 2026-12-16 with [ADR-0012](adr/0012-issue-carries-its-own-planning.md); they are in git history, with the scripts that only served GitHub Projects (`issue_writes.rs`, `aliased_mutations.rs` and the `project*` ones). Answers about Projects that remain below are history: the product reads one only to copy it.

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
| How much does listing what the user can sync cost? | 1 point for 100 repositories (owner, collaborator, organization member) plus the user's Projects and those of up to 20 organizations. Since 2026-12-16 each Project also lists its first 20 linked repositories: GitHub's formula then gives up to 5 points for that first page (473 connections, not measured live). |
| After the initial read, does the database match the website? (2026-12-10) | Yes, read-only, for the owner's account (`scripts/proof/db_matches_site.rs`). The engine read `kuxyy/pard` and "teste marco 0" into a fresh data directory through the facade; the proof read the same data through GraphQL on its own and compared: 3 issues (number, title, body, state, labels, `updated_at`), 2 links, 2 Project items (content and 3 field values, `updated_at`). No difference. Not compared: assignees (not stored yet) and links of closed issues (the links Reader reads open issues only). The run spent 4 GraphQL points and 2 REST requests. |
| Does one REST list per repository read every issue's comments, and is it free when nothing changed? (2026-12-11) | Yes, read-only (`scripts/proof/read_comments.rs`). `GET /repos/kuxyy/pard/issues/comments?sort=updated&direction=asc&per_page=100` returned the repository's comment with its issue number (last segment of `issue_url`), oldest update first, with an `ETag`; the same page with `If-None-Match` answered `304` at no cost, and `since` set to the newest comment's `updated_at` returned that comment again (`since` is inclusive). |
| Are pull request comments in that list, and how are they told apart? (2026-12-11) | Yes. Their `issue_url` also ends in `/issues/<n>`, but their `html_url` has `/pull/<n>` (checked on `cli/cli`'s latest 30: 28 issue comments, 2 pull request comments). The adapter leaves them out by `html_url`. A deleted comment is not in the list, so the cache cannot learn about it from this read. |
| Any side effect to know when writing to a Project? | Setting Status to Done runs the Project's built-in workflow, which closes the issue and moves its date. The proof uses Todo and In Progress only. |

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
- **An issue edit moves its Project item's `updatedAt` about a second later.** The Project's REST `ETag` then changes, so the next Project items read is a `200` (1 request) with unchanged values. The Replica should emit no event when an upsert brings a newer `updatedAt` with the same values, or accept one event that changes nothing on screen.
- **A create that timed out is `unknown`, never resent blindly** ([ADR-0008](adr/0008-engine-facade-and-replica.md) decision 3). Proposed for the Sender (the owner decides):
  - A failure before the request left (`reqwest`'s `is_connect()`, DNS) goes back to `pending` and is sent again.
  - A client timeout, a dropped connection after sending, or a `502` or `504` marks the entry `unknown`. A `4xx` rejects it.
  - The "one cheap read" for an `unknown` entry waits about 5 s, then lists the newest issues by the viewer (1 REST request) or the issue's comments with `since` set a minute before the send. It matches the exact title and body, or the exact comment body, created after the send. If it doesn't match, it reads once more about 30 s later before going back to `pending`. The search API is not used: it lags and spends its own limit.
  - Decided by the owner on 2026-12-11: match by exact text, with no marker in bodies ([decision log](adr/README.md#decision-log)).
- **The Budget should not trust one GraphQL `x-ratelimit-used` reading.** Readings alternate between two counters, so the latest one can be lower than the one before. Keeping the highest `used` (lowest `remaining`) per `reset` window would avoid relaxing the pacing by mistake.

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

Milestone 3 ([ADR-0004](adr/0004-rate-limit-budget.md) decision 5). Done on 2026-12-11 with `scripts/proof/aliased_mutations.rs` (`cargo run -p engine --example aliased_mutations`), run twice against a throwaway Project linked to `kuxyy/pard` and test issues #1, #2 and #3 (Status toggled between `Todo` and `In Progress` only; never `Done`). Each run removed all 3 items and deleted the throwaway Project at the end (`throwaway Project still present: false`).

| Question | Answer |
|---|---|
| How many primary GraphQL points does one request with several aliased mutations cost? | **1 point** per request, regardless of alias count (measured via `x-ratelimit-used` and `GET /rate_limit` on batches of 3 `addProjectV2ItemById`, 3 `deleteProjectV2Item`, 5 mixed with partial failures, and 10, 20, 25 and 50 `updateProjectV2ItemFieldValue`). |
| How does an aliased batch count against secondary limits (5 points/request and 80/min / 500/h content limit)? | **Per HTTP request, not per alias.** GitHub's [GraphQL rate-limit docs](https://docs.github.com/en/graphql/overview/rate-limits-and-query-limits-for-the-graphql-api) charge 5 secondary points per "GraphQL request with mutations" (2,000 points/min) and cap "content-generating requests" at 80/min and 500/h. In run 2, 5 sequential requests of 20 aliased `updateProjectV2ItemFieldValue` each (**100 mutations in 14.7 s**) all answered `200 OK` with no `403`/`429` and no `retry-after`. |
| What is the largest batch GitHub accepts (with the full `ITEM_FRAGMENTS` selection)? | **~36 aliases** before GitHub's per-query resource budget stops execution. Measured latencies: 3 aliases = 575–792 ms (3/3 OK), 10 = 1,371 ms (10/10 OK), 20 = 2,097–2,958 ms across 5 runs (20/20 OK), 25 = 3,292 ms (25/25 OK), 50 = 4,173 ms (**failed at alias 37**: `m0..m35` succeeded, `m36` failed mid-field-resolution and `m37..m49` returned `null` with `type: "RESOURCE_LIMITS_EXCEEDED"`). The Sender caps batches at **20** aliases (~2.4 s, ~45% margin below the observed ceiling). |
| Does one bad alias fail the whole request, and how does the response report it? | **No.** A 5-alias batch with 2 invalid node IDs (`I_nonexistent_id` on `addProjectV2ItemById` and `PVTI_nonexistent_id` on `updateProjectV2ItemFieldValue`) answered `200 OK`: the 3 valid aliases applied and returned their items in `data.m0`, `data.m2`, `data.m4`; the 2 invalid aliases returned `data.m1: null` and `data.m3: null`, with `errors` carrying `path: ["m1"]` and `path: ["m3"]`, `type: "NOT_FOUND"`, and `message`. Deep field errors (as seen on `m36` above) still have the alias name as `path[0]`. |

Consequences for milestone 3:

- Batching 20 `addProjectV2ItemById` or `updateProjectV2ItemFieldValue` mutations per GraphQL request turns a 300-issue bulk add from 300 requests (> 1 h under ADR-0004's 250/h share) into **15 requests** (~36 s, 15 primary points, 15 content-generating requests — well inside ADR-0004's 40/min and 250/h shares).
- The Budget counts **1 write per batched HTTP request** (and 1 primary GraphQL point), matching how GitHub counts both primary and secondary limits.
- Partial failures are settled per alias using `errors[].path[0]`: valid aliases confirm and bad aliases reject (or retry on `RESOURCE_LIMITS_EXCEEDED` / `RATE_LIMITED`) independently.

## Part 2

Milestone 6. Done on 2026-12-12 with `scripts/proof/api_proof_part2.rs` (`cargo run -p engine --example api_proof_part2`) using a real `pard` OAuth device-flow token (`repo project read:org notifications`, intentionally without `workflow`), a parallel `gh` OAuth token (`gist read:org repo workflow`, intentionally without `notifications`), a private throwaway repository (`kuxyy/pard-api-proof-m6`), 10 active account repositories, and 10 large public repositories (`cli/cli`, `tauri-apps/tauri`, `astral-sh/ruff`, `denoland/deno`, `vercel/next.js`, `facebook/react`, `golang/go`, `rust-lang/rust`, `microsoft/vscode`, `kubernetes/kubernetes`).

| Question | Answer |
|---|---|
| Are the REST and GraphQL limits separate? Do the agents (`gh`, MCP) spend the same limit as the app? | **Separate: yes. Shared across apps: yes, proven directly.** REST calls via `gh` moved `core.used` observed by the `pard` OAuth token while leaving `graphql.used` untouched, and 3 GraphQL queries via `gh` (`rateLimit.used`: 14 → 15 → 16) were followed immediately by `pard`'s next GraphQL query reading `used: 17` while `core.used` stayed flat. Every OAuth app authorized by the user draws from the same primary and secondary buckets. |
| Is a `304` response with ETag or `Last-Modified` free of rate-limit cost? | **Yes for `If-None-Match` (`ETag`); watch out for `If-Modified-Since` on `/notifications`.** Measured `core.used` delta = **+0** on `304 Not Modified` across `GET /pulls`, `/actions/runs`, `/releases`, `/events`, `/git/trees/{branch}?recursive=1`, `/commits/{sha}/check-runs`, and `/notifications` (both `all=false` and `all=true`) when sending `If-None-Match`. On `/notifications`, repeating the `Last-Modified` header via `If-Modified-Since` answered `200` (+1 request) for both `all=false` and `all=true`, whereas `If-None-Match` with the `ETag` answered `304` (+0). Across 10 active account repos (40 REST calls), a warm `If-None-Match` cycle hit **40/40 `304` (+0 cost)**. |
| Does a check finishing change the PR's `updatedAt`? | **No.** On PR #1 in `kuxyy/pard-api-proof-m6`, `PR.updatedAt` was `2026-12-12T18:49:59Z` when opened; the `pull_request` check run completed at `18:50:04Z` (`rollup: SUCCESS`); re-reading both GraphQL `updatedAt` and REST `updated_at` afterwards still returned `2026-12-12T18:49:59Z`. Check readers cannot rely on `PR.updatedAt` to detect check completion. |
| How much does re-reading the `statusCheckRollup` of 50 open PRs cost? | **1 GraphQL point** for 50 open PRs with `statusCheckRollup { state }` or `contexts(first: 20)` (`cli/cli`: `cost=1`), and **3 points** with heavy nested selections (`contexts(first: 100)` + `reviews(first: 20)` + `reviewRequests(first: 10)` + `closingIssuesReferences(first: 10)`). **Large-repo risk:** on `microsoft/vscode` (3,454 open PRs), `pullRequests(first: 50, orderBy: UPDATED_AT)` (and `first: 25`) hit GitHub's 10 s timeout (`502`/`504` non-JSON HTML), while `first: 20` succeeded at `cost=1`. Across 10 large public repos (450 PRs read), `statusCheckRollup { state }` cost **9 points total** (1 point per repo). |
| Does the `created>=` filter on runs return runs whose state changed, or only new ones? | **Only new runs.** After re-running failed jobs on run `49012415864` (`created_at: 18:50:23Z`, `run_attempt: 2`, `run_started_at: 18:50:37Z`, `updated_at: 18:50:41Z`, `status: in_progress`), `GET /actions/runs?created=>=2026-12-12T18:50:37Z` returned `total_count: 0` (`includes_rerun: false`). The filter checks original `created_at` only and misses state transitions and re-runs. |
| Can the tail of a job's log be read without downloading the whole zip? | **Yes, with `HEAD` + explicit byte range (not suffix range).** `GET /repos/{o}/{r}/actions/jobs/{job_id}/logs` answers `302 Found` to an Azure Blob Storage signed URL serving **plain text** (`text/plain`, not a zip — only `/actions/runs/{id}/logs` is a zip), with `Accept-Ranges: bytes` and `Content-Length` (`45,765` bytes in the proof). Sending suffix `Range: bytes=-2048` is ignored by Azure Blob Storage (`200 OK`, full 45,765 bytes returned). Reading `Content-Length` with `HEAD` and sending an explicit `Range: bytes=43717-45764` answered **`206 Partial Content`** (`Content-Range: bytes 43717-45764/45765`, `2,048` bytes) containing the failed step's tail marker. |
| Does the notifications `X-Poll-Interval` allow refreshing every 60 s? | **Yes.** `GET /notifications` returned `X-Poll-Interval: 60` on both `200` and `304` responses (both `all=false` and `all=true`). Using `If-None-Match` makes unchanged 60 s polls free (`304`, +0 cost). `PATCH /notifications/threads/{id}` answered `205 Reset Content` (empty body, +1 REST request). |
| Can the repository events API (`/repos/{o}/{r}/events` with ETag) work as a cheap "something changed" probe? How late is it? | **Only partially — fast (~3.4 s), free on `304`, `X-Poll-Interval: 60`, but blind to checks and Actions runs.** `PullRequestEvent` appeared in `/events` **3.4 s** after PR creation, and unchanged polls answered `304` at cost 0. However, after the `pull_request` check run completed, `/events` only contained `["PullRequestEvent"]` — check runs and workflow runs do not emit repository events. |
| Does the mutation response bring the whole object, with `updatedAt`, so the cache can be updated without a re-fetch? | **PRs, releases and documents: yes (with caveats for Actions).** Issues, comments and Project items were proven in milestone 3 ([issue writes](#issue-writes)). New screens: `convertPullRequestToDraft`, `markPullRequestReadyForReview` and `mergePullRequest` return the updated `pullRequest` with `isDraft`, `state`, `mergedAt` and `updatedAt` matching an immediate REST read (`mergePullRequest`: 1 GraphQL point); `deleteRef` returns `clientMutationId` (no errors); `addPullRequestReview(APPROVE)` on the viewer's own PR returns `UNPROCESSABLE` (`Can not approve your own pull request`). Releases: `POST /releases` (draft) and `PATCH /releases/{id}` (publish) return the full release object matching an immediate `GET` (`POST /releases/generate-notes` returns `{ name, body }`; `DELETE` answers `204`). Documents: `createCommitOnBranch` returns `{ commit { oid committedDate messageHeadline tree { oid } } }` (1 GraphQL point). Actions: `workflow_dispatch` (`204`, run visible after **3.6 s**), `rerun-failed-jobs` (`201 {}`) and `cancel` (`202 {}`) return no run object, so the Actions Reader observes their state on the next poll. |
| How much does reading the `docs/` tree cost, and how much does `createCommitOnBranch` cost and accept per call? | **Subtree REST or GraphQL: 1 request / 1 point; avoid whole-repo recursive trees on monorepos.** `GET /git/trees/HEAD?recursive=1` cost 1 REST request (free `304` on ETag), but on `vercel/next.js` it returned **55,397 entries (14.8 MB)**. Resolving the `docs` directory SHA from the non-recursive root tree and calling `GET /git/trees/{docs_sha}?recursive=1` returned only **529 entries (136 KB, 109× smaller)** with `truncated: false` and its own `ETag`. GraphQL `object(expression: "HEAD:docs")` cost **1 point** (2 levels). `createCommitOnBranch` cost **1 GraphQL point** per atomic multi-file commit (tested with 2 additions, and with edit + delete + a **190 KB** Markdown file in 2.3 s). A stale `expectedHeadOid` returned GraphQL error `type: "STALE_DATA"`, confirming [ADR-0007](adr/0007-documents-as-markdown-in-repo.md). |
| Can a create (issue, comment) that timed out have created the object? | Yes, observed for a comment cut by a client timeout. GitHub has no idempotency key, and `clientMutationId` does not deduplicate ([issue writes](#issue-writes)). |
| How does one GraphQL request with several mutations (aliases) count against the secondary limits? | **1 primary point and 1 content-generating request** (5 secondary points) per HTTP request, not per alias ([aliased mutations](#aliased-mutations-batching), 2026-12-11). 5 requests × 20 aliased `updateProjectV2ItemFieldValue` (100 mutations in 14.7 s) all answered `200 OK`. Batches hit `RESOURCE_LIMITS_EXCEEDED` around 36 aliases (at 50); 20 is safe (~2.4 s). Partial failures answer `200 OK` with per-alias `data.<alias>: null` and `errors[].path[0]` naming the failed alias. |
| Which scopes does the token need besides `repo` and `project` (`workflow`, `notifications`)? | **Neither `notifications` nor `workflow` is required for milestones 7–11 when `repo` is already granted.** Proven empirically: `gh` (without `notifications`, with `repo`) succeeded on both `GET /notifications` (`200`, `x-accepted-oauth-scopes: notifications, repo`) and `PATCH /notifications/threads/{id}` (`205`). The `pard` OAuth token (without `workflow`, with `repo`) succeeded on `workflow_dispatch` (`204`), `rerun-failed-jobs` (`201`), `cancel` (`202`), `mergePullRequest` (`200`), releases, and `createCommitOnBranch` on `docs/`. It was refused **only** when committing `.github/workflows/proof.yml` (`FORBIDDEN`), which is explicitly out of scope for pard ([milestone 9](roadmap/09-actions.md)). Requesting `notifications` explicitly remains harmless and clarifies intent if `repo` is ever narrowed. |
| Do merge, re-run and `workflow_dispatch` work with an OAuth device-flow token? | **Yes — all three proven with `pard`'s OAuth App device-flow token (`CLIENT_ID: Ov23li0QCnpgVjhznQ5p`)** using scopes `repo project read:org notifications`: `mergePullRequest` (`SQUASH`) merged PR #1 (`state: MERGED`), `workflow_dispatch` with inputs answered `204`, `rerun-failed-jobs` answered `201`, and `cancel` answered `202`. |

### Rate-limit budget with 10 active repositories and large repos (2026-12-12)

Measured across 10 active account repositories (`kuxyy/pard` and 9 others) and 10 large public repositories (up to 3,454 open PRs and 55k files), with `gh` issuing concurrent calls on the same account bucket:

- **Warm REST probes (`If-None-Match`):** 40/40 `304` (+0 cost) on the 10 account repos; 26/30 `304` on the 10 high-traffic public repos (only 4 endpoints changed mid-run).
- **GraphQL PR rollups:** 9 points total across 10 large public repos (450 open PRs read with `statusCheckRollup { state }`).
- **Projected hourly usage (10 active repos, focused + background mix per ADR-0004, including M1–M5 readers):**
  - **REST:** ~500–650 requests/h (**10–13%** of 5,000/h) — notifications at 60 s (`304` = 0), runs/releases/docs trees via `ETag` (`304` = 0), focused in-progress run polling at 15 s only while a run is active, plus M1–M5 readers (~244/h peak).
  - **GraphQL:** ~200–400 points/h (**4–8%** of 5,000/h) — focused repo PR rollups at 60 s (60 pts/h), background repos at 10 min (54 pts/h), PR details on demand, and `createCommitOnBranch` / PR writes (1 pt each).
  - Stays well under ADR-0004's **30% (1,500/h)** target on both primary limits, leaving >70% headroom for agents (`gh` / MCP) sharing the same account.

### Consequences for milestones 7–11

- **PRs & checks (milestone 7):** Do not rely on `PR.updatedAt` or `/events` to detect check completion, and note that REST `GET /repos/{o}/{r}/pulls` **ignores `since`** (proven: `since=2099-01-01T00:00:00Z` still returned 5 open PRs) — incremental PR sync must use `sort=updated&direction=desc` + `ETag` (or GraphQL `orderBy: UPDATED_AT DESC`). Keep PR list GraphQL queries light (`statusCheckRollup { state }` only, never `contexts(first: 100)` in list queries), and adapt page size down (e.g. `first: 20`) or query specific open PRs by `nodes(ids: [...])` if a huge repo returns `502`/`504`. A full single-PR detail query (`body`, `files(first: 100)`, `comments(first: 50)`, `reviews(first: 50)`, `closingIssuesReferences`, `contexts(first: 100)`) cost **1 GraphQL point** on `cli/cli#15247`.
- **Inbox (milestone 8):** Poll `GET /notifications` every 60 s (`X-Poll-Interval: 60`) using **`If-None-Match` (`ETag`)**, not `If-Modified-Since` (which returned `200` and cost 1 request even when unchanged). Note that `ci_activity` notifications arrive with `subject.type = "CheckSuite"`, `subject.url = null`, and `subject.latest_comment_url = null` (unlike `PullRequest` notifications, which populate both URLs), so Inbox cannot rely on `subject.url` to link CI alerts to runs/PRs.
- **Actions (milestone 9):** Do not use `created>=` to detect re-runs or state transitions; use `ETag` on `/actions/runs` plus `status=in_progress` / `status=queued` for active runs. For job log tails, `/actions/jobs/{id}/logs` already returns `302` while a job is `in_progress` (verified on `rust-lang/rust` job `150760667692`); follow the `302`, send `HEAD` for `Content-Length`, and request an **explicit** `Range: bytes=(len-N)-(len-1)` (not suffix `bytes=-N`, which Azure Blob Storage ignores).
- **Documents (milestone 11):** Never call `GET /git/trees/HEAD?recursive=1` on the whole repository; resolve the chosen docs folder's tree SHA from the non-recursive root tree and poll `GET /git/trees/{docs_sha}?recursive=1` with `ETag`. Batch-fetching 20 changed `.md` blobs in a single aliased GraphQL query (`b0: object(oid: ...) { ... on Blob { byteSize text } }`) cost **1 GraphQL point** (vs 20 REST requests). Keep `createCommitOnBranch` with `expectedHeadOid` and handle `STALE_DATA` per [ADR-0007](adr/0007-documents-as-markdown-in-repo.md).
- **OAuth scopes:** `pard`'s current `repo project read:org` already covers PRs, checks, Actions control, Releases, Documents (outside `.github/workflows/`) and Notifications; no re-authorization is strictly forced for existing users, though adding `notifications` makes the permission explicit.
- **Remaining write-only edge cases to verify during milestones 7 & 11:** `addPullRequestReview` (`APPROVE` / `REQUEST_CHANGES`) on a PR opened by another author, `POST /check-suites/{id}/rerequest` for third-party checks, and the exact GraphQL error from `createCommitOnBranch` against a branch-protected default branch.

## Idle probe proofs (Issue #31)

Done on 2026-12-13 with `scripts/proof/idle_probes_proof.rs` (`cargo run -p engine --example idle_probes_proof`) using a fresh `pard` OAuth device-flow token (`repo project read:org notifications`), against `kuxyy/pard`, a throwaway Project (#15, deleted at the end), and 10 large public repositories.

| Question | Answer |
|---|---|
| Does `GET /repos/{o}/{r}/actions/runs/{id}/attempts/{n}/jobs?per_page=100` return an `ETag` and answer a free `304`? | **Yes.** Initial `GET` answered `200` (`core.used` `+1`) with an `ETag`; repeating with `If-None-Match` answered **`304 Not Modified` with `core.used` `+0`**. |
| Do Project field, option, title, or workflow edits move `GET /users/{login}/projectsV2/{n}` or `GET /users/{login}/projectsV2/{n}/fields` `ETag`s? | Both endpoints answer **`304` (`+0`)** when idle. `createProjectV2Field` and `updateProjectV2Field` (adding a single-select option) both moved **`/projectsV2/{n}/fields` (`200`)** while leaving `/projectsV2/{n}` at `304`. `updateProjectV2` (renaming the Project title) moved **`/projectsV2/{n}` (`200`)** while leaving `/fields` at `304`. `deleteProjectV2Workflow` moved neither (`304` on both). |
| What does aliasing 10 repositories with right-sized `issues(first: N)` cost for `links` in one GraphQL request, and do link events appear in `/issues/events`? | **Cost scales with total `first` (`ceil(sum(first) / 50)`):** across 10 aliased repositories with `subIssues(first: 50)` and `blockedBy(first: 50)` (same cost with `first: 10`), `first: 5` cost **1 point**, `first: 10` cost **2 points**, `first: 20` cost **4 points**, and `first: 50` cost **10 points** (vs 20 points unbatched at `first: 100` per repo). `/repos/kuxyy/pard/issues/events` returns a free `304` (`+0`) but its recent 30 events contained no sub-issue or dependency link events. |
| Do >100-item `/releases`, `/tags`, and `/milestones` lists support conditional `304` on page 1 and empty trailing pages? | Page 1 answered **`304` (`+0`)** on all three. Empty trailing `page=999` answered **`304` (`+0`)** on `/tags` and `/milestones`, but **`422 Unprocessable Entity` (`+1`, no `ETag`)** on `/releases` (GitHub caps release offset pagination). Per-page `ETag`s over pages `1..=N` are free whenever the last page has room left (`< 100` items), without ever probing an out-of-bounds page. |

Consequences for issue #31:

- **Stuck Actions run jobs (`list_run_jobs`):** send `If-None-Match` on page 1 when jobs fit on one page; idle stuck-run job checks drop from `12 / 12` REST/h to **`0 / 0`**.
- **Project layout refresh:** probe both `GET …/projectsV2/{n}` (items + `title`, parsing `"title"` directly from the `200` JSON at 0 GraphQL cost) and `GET …/projectsV2/{n}/fields` (`Fields` + `options`) with `If-None-Match` on the short **25 s focused / 5 min background** interval (free `304` when idle), and keep a slow workflow-only GraphQL layout fallback (60 min focused / 6 h background), cutting idle layout spend from `6 / 1` to **`1 / 0`** GraphQL points/h per Project while detecting both `Fields` and `title` edits within 30 s. Issue #35 replaced that per-Project fallback with one batched `nodes(ids:)` workflows-only query across every chosen Project (1 GraphQL point, 10 min focused / 60 min background), also run at once on focus return from a Project's Workflows page and from Sources ([polling.md](polling.md)).
- **Links (`list_issue_links`):** batch chosen repositories with open issues into aliased GraphQL queries sized to each repository's cached open-issue count (paging follow-up cursors if `hasNextPage` is true), cutting 10×20-issue idle spend from `120 / 20` to **`24 / 4`** GraphQL points/h.
- **Large `/releases`, `/tags`, `/milestones` lists (>100 items):** keep per-page `ETag`s whenever the last page has `< 100` items (dropping ETags only on exact multiples of 100), making multi-page lists free (`304`) when idle without risking `422` on trailing empty pages.

## Native issue planning

Groundwork for [ADR-0012](adr/0012-issue-carries-its-own-planning.md). Done on 2026-12-16 with `scripts/proof/native-issue-planning.sh`, run once in `kuxyy/pard` (public, personal account) with the token of `gh` (`gist`, `read:org`, `repo`, `workflow`; no `project`). The script created one issue, one milestone and two labels and deleted them; the priority script created and deleted one more issue. The status was also changed on test issue #1 and put back to Backlog.

| Question | Answer |
|---|---|
| Is the status there without a Project? | Yes. REST issues carry `status { id, name, category }`, GraphQL has `Issue.status`, and `GET /repos/{o}/{r}/planning-statuses` lists Draft, Backlog, Todo, In progress, In review, Done, Not planned and Duplicate. The status API is in public preview. |
| What status does an issue get when its creator sets none? | Backlog, already in the create's response. |
| Can a token with only `repo` access change it? | Yes: `setIssueStatus(input: { issueId, statusId })`, with no `project` scope. The response carries the status, labels, milestone and the new `updatedAt`. |
| Does the issues read notice a status, label or milestone change? | Yes. Each one moved `updated_at`, and the `If-None-Match` probe went from `304` to `200`. `since` missed a status change 1 s after it and showed it about 5 s after. |
| And when a milestone's date moves? | The issue's `updated_at` does **not** move, so `since` cannot bring it. Milestones need their own read. The probe answered `200` in this run. |
| Can the server filter by label and by milestone? | Yes, both filters returned exactly the created issue. |
| What does one read of everything cost? | 2 GraphQL points for `issues(first: 100)` with status, milestone, 20 labels and 25 field values each. |
| Can priority be an issue field? | **Yes.** Run with `scripts/proof/native-priority-field.sh` after the owner pressed the starter fields button in GitHub's settings; before that, every repository answered zero fields. `repository.issueFields` then listed Priority (Urgent, High, Medium, Low), Effort, Start date and Target date, all `RESTRICTED`. With only `repo` access, `createIssue` took the priority and the status in one call, and `setIssueFieldValue` changed and cleared it, answering the new values and `updatedAt`. REST issues carry the value in `issue_field_values`. |
| Does the issues read notice a priority change? | Yes. `updated_at` moves, and both the probe (`200`) and `since` showed the new value 1 s later. |
| Can statuses be customized? | No. The schema's only status mutation is `setIssueStatus`, and REST only lists them. The same eight came back from the 25 repositories (21 private, 2 of those in organizations) and the seven public ones. |

| Are closing and status one thing? | Yes. Setting Done closes the issue as completed and Not planned closes it as not planned; setting an open status reopens it. `closeIssue` sets Done and `reopenIssue` sets Backlog. |
| Can different changes share one request? | Yes. Status, field and milestone changes as aliases of one mutation cost 1 point, and a bad alias fails alone. |
| Are status ids the same in every repository? | Yes, in every repository checked. pard still reads them per repository. |
| What do the definitions cost? | 1 point for the statuses and issue fields of several repositories in one query. |

Not run: writes on a private or an organization repository, and pard's own OAuth token.

## Projects sync file

Groundwork for the sync of [ADR-0013](adr/0013-pard-projects-group-issues.md). Done on 2026-12-17 with `scripts/proof/projects-sync-file.sh` on a throwaway branch of `kuxyy/pard`, deleted at the end, with the token of `gh` (`repo`).

| Question | Answer |
|---|---|
| Does an unchanged file cost anything to read? | No. `GET /repos/{o}/{r}/contents/{path}` has an `ETag`; the same read with `If-None-Match` answered `304` and spent nothing. After a change it answered `200`. |
| Can one computer overwrite another's change by accident? | No. `PUT …/contents/{path}` carries the `sha` of the version it replaces. An old `sha` answered `409`, and a create of a file that already exists, with no `sha`, answered `422`. |
| And two writes at the same instant? | One answered `200` and the other `409`. |
| Writing the same content again? | Accepted, with one more commit, so pard compares before writing. |
| A missing file? | `404`. |

Not run: creating the private repository (the token of `gh` could not delete it after).

## Copy from a GitHub Project

The preview of [ADR-0012](adr/0012-issue-carries-its-own-planning.md) point 6, read-only, on "teste marco 0". Done on 2026-12-17 with `scripts/proof/copy_preview.rs` and the token of `gh` (`repo`, `read:org`, `read:project`).

| Question | Answer |
|---|---|
| Do the list of Projects and a page of items read with `read:project` alone? | Yes. 1 point each; the test Project has 13 items, one page. |
| Are the fields found by name and type? | Yes: Status, `Prioridade` as priority, the iteration `Ciclo` as milestone. |
| Is the plan right? | Yes, checked against a separate query. 6 open issues get their status. Left out: 6 closed issues, one open issue that is Done in the Project, and `Ciclo 1`, which has no milestone of that name. |

Not run: the write, more than one page, and a Project with priorities set or an estimate field.

## Opening a pull request: one query, and batches for the warm-up

Proof: `cargo run -p engine --example pr_detail_timing` (`scripts/proof/pr_detail_timing.rs`), read-only, on `kuxyy/pard` (23 pull requests), 2026-12-18. Time includes the network round trip from the developer's machine.

| Read | GraphQL points | Time |
|---|---|---|
| The pull request list (23 PRs), now with each description | 1 | |
| The five collections of one PR, one query each (what a click did) | 5 | 2.0 s |
| The five collections of one PR in one query (`PrDetailAllQuery`) | 1 | 0.51 s |
| One batched query (`nodes(ids:)`), 1 PR | 1 | 0.51 s |
| the same, 5 PRs | 1 | 0.96 s |
| the same, 10 PRs | 1 | 1.55 s |
| the same, 20 PRs | 1 | 2.63 s |
| the same, 23 PRs | 2 | 3.36 s |

GitHub bills nested connections by the nodes they ask for, so a batch has a ceiling: one point up to 20 pull requests of `first: 50` reviews, `first: 50` comments, `first: 50` timeline items, `first: 100` files and `first: 50` check contexts, two points at 23. The time grows with the answer's size, so the warm-up reads ten at a time (`PR_DETAILS_PER_BATCH`): one point and about 1.5 s per batch, far from a user's click.

## Pull request edit

`updatePullRequest` through the adapter (`edit_pr`), and the issue-comment mutations on a pull request's conversation comments (a PR's comments are `IssueComment` nodes, so `editComment` and `deleteComment` write them unchanged). Script: `scripts/proof/pr_edit.rs` (`PARD_TOKEN=… PARD_TEST_PR=<n> cargo run -p engine --example pr_edit`), on a test pull request of `kuxyy/pard` only; it restores the title and body and checks them byte for byte.

Offline (FakeGithub and the request builders): only the texts given are sent, the body goes as typed (CRLF, trailing spaces), and the answer carries title, body and `updatedAt`, so the confirmed write lands in the cache and is never read again.

Live result (2026-12-18, throwaway draft PR #52 of `kuxyy/pard`, closed and its branch deleted afterwards; the owner approved it): all steps passed.

- `edit_pr` with a body only costs 1 GraphQL point. The answer holds the title untouched, the body as typed (CRLF, trailing spaces and a tab kept, 217 bytes) and a new `updatedAt`; REST reads the same bytes back.
- `edit_pr` with a title only leaves the body as it was.
- A comment posted on the PR (`add_pr_comment`) is an `IssueComment`: `updateIssueComment` edits it (the answer names the PR as its issue, `issue_number` 52) and `deleteIssueComment` deletes it, with no change to the adapter.
- The original title and body (163 bytes) were put back and read back byte for byte.
