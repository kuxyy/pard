# Milestone 7: PRs and checks

- **Status:** Implemented, live check pending
- **Depends on:** Milestone 6

## Goal

Follow and close an agent's PR without opening the browser.

## Deliverables

- PR list grouped by state.
- PR detail: reviewers, checks with the failed step, changed files, comments.
- Checks in the issue detail.
- Actions: comment, approve, request changes, ready and draft, re-run checks, merge, delete the branch.

## Implementation contract

Apply the [shared contract](README.md#implementation-contracts-for-milestones-710) and [M6 findings](../api-proof.md#part-2).

### Reads and projections

- Input is the chosen repositories, viewer ID, known agent IDs and visible PR IDs. Classify authors as viewer first, then known agent, then other. Preserve the actual author when an agent shares the viewer's account.
- Return one summary per PR ID with repository, number, title, author, labels, state, draft flag, head OID, review decision, requested reviewers, check rollup and merge eligibility. Filter by author class, repository and label. Keep closed and merged records available by ID and remove them from open groups.
- Assign one group in first-match order: draft, checks failed, changes requested, conflicts, checks running, needs review, then ready to merge, blocked or checking by merge eligibility. Ready requires confirmed merge eligibility with no outstanding required review or check. Unknown eligibility never implies ready. Show the review and check summaries even when another condition wins.
- Page PRs by descending `UPDATED_AT` through the previous watermark, including ties. Deduplicate by ID. On 502/504 retry the same boundary with a smaller page (50 to 20), then back off. Read only rollup state in the list. Refresh current heads for viewer, agent and visible open PRs independently within the focused 60 s Inbox budget, even with an unchanged PR timestamp.
- Detail adds body, closing issue IDs, reviews, comments, timeline, files with additions/deletions and check contexts. Page each collection independently. Key checks by repository, head OID and context identity (CheckRun ID or StatusContext name and source). A new head detaches old checks immediately. Issue detail joins each linked PR to its current summary.
- Show failed step names when an Actions job can be identified. Keep external status, provider link and missing step information distinct. Pass repository, run and job IDs to M9 when known. Emit PR opened, review requested, review received and check failure facts for M8 with their source IDs.

### Actions

| Input | Result |
|---|---|
| PR ID and comment body | Append the returned comment once. Keep the draft on refusal. |
| PR ID, reviewed head OID, approve or request changes, review text | Require text for changes. Reject self-approval and self-requested changes. Show the returned review against its reviewed commit. |
| PR ID and desired draft flag | Apply the returned draft flag and regroup. |
| Failed check target and head OID | Retry supported failed jobs once per run or request a supported suite re-run. Disable unsupported contexts. Keep the previous result until a Reader observes a change. |
| PR ID, expected head OID and repository default merge method | Send the head precondition. A changed head, policy refusal or conflict leaves the PR open and displays the reason. Only a confirmed merge removes it as merged. |
| Merged PR ID and explicit head repository/ref ID | Delete only the selected source branch on a separate request. Reject the default branch or a known changed ref. Failure leaves the merge intact. |

## How to check

- **Engine tests.** Cover tied timestamps, a timed-out page, concurrent draft/failure/approval, a failed check with unchanged PR timestamp, a late old-head response, multiple issue links and a refused merge. Verify a shared run gets one retry and a lost comment response creates no duplicate.
- **UI tests.** Filter and open by keyboard, inspect a failed step from a linked issue, recover a rejected review draft and verify focus after merge.
- **User.** Take an agent's PR from open to merged without opening the browser.

## Out of this milestone

- Line-by-line review.

## Questions and risks

- M6 measured light rollups. Verify reviews on another author's PR and third-party suite re-requests separately. Self-review refusal proves neither success path.

## References

- [prd.md › Screens](../prd.md#screens)
