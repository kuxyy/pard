# Milestone 9: Actions

- **Status:** Implemented, live check pending
- **Depends on:** Milestone 6

## Goal

Follow and control Actions runs from the app.

## Deliverables

- Runs per repository and per workflow; detail with jobs and the tail of the failed step's log.
- Re-run (all or only failed jobs), cancel and `workflow_dispatch` with inputs.

## Implementation contract

Apply the [shared contract](README.md#implementation-contracts-for-milestones-710) and [M6 findings](../api-proof.md#part-2).

### Reads and transitions

- Input is a chosen repository, optional workflow ID and page cursor. Return workflows and recent runs with run ID, workflow ID, attempt, status, conclusion, head SHA, branch, actor, start and end times. Compute elapsed time from the injected clock while active. Detail selects a run and attempt and returns jobs by ID with ordered steps, timing and conclusions.
- Probe the runs list with ETag and track queued and in-progress runs across pages. Follow known active IDs to a terminal result even if they leave the active list. Refresh running state within 15 s under normal budget. Include older re-runs through active status queries. A creation-time cutoff misses them.
- Compare attempt first, then freshness within an attempt. A higher attempt replaces the current summary and starts a separate job set. Late jobs remain attached to the earlier attempt. Share the job lookup and failed-job retry with M7.
- Emit failure on a failed conclusion. For Inbox, use 30 minutes without a status or step transition as the initial stuck threshold for queued or running attempts. Start timing at the last observed transition, require a fresh active observation and clear the condition on progress or completion. A stalled Reader alone cannot establish a stuck run. Before a run is called stuck, the Runs Reader reads its jobs (at most two runs per read, a stuck run again every 5 minutes times the Budget's stretch): a job or step change, or a job or step that started or finished after the last transition, is progress. A newer run `updated_at` alone is not.

### Commands

| Input | Expected result |
|---|---|
| Workflow ID, ref and named inputs | Offer dispatch only for a dispatchable workflow. Resolve the input schema for the selected ref, apply defaults and validate required fields, types and choices. A 204 acknowledges dispatch. |
| Run ID, observed attempt and mode (all or failed jobs) | Require a completed current attempt and failures for failed-only mode. A 201 acknowledges retry. |
| Run ID and observed attempt | Require an active current attempt. A 202 acknowledges cancellation. |

Reject a known stale attempt before sending. Display acceptance separately from run state. The next scheduled read supplies actual runs and conclusions. Do not synthesize a run ID, attach an ambiguous concurrent dispatch or repeat a dispatch after a lost response without evidence it failed.

### Failed step log

For a selected job and positive byte limit N, request the job log redirect. Keep the signed URL transient and GitHub credentials on the GitHub origin. Read length L with HEAD. For L = 0 return empty. Otherwise request bytes `max(0,L-N)` through `L-1` inclusive. Require a matching 206 range and cap the read at N bytes. Stop on an ignored range, expired URL or missing length and expose an unavailable tail with retry. Never download the run archive. Label text as a failed step only when its boundaries are known, otherwise show a job tail. Keep log text out of the startup snapshot.

## How to check

- **Engine tests.** Simulate a delayed dispatch, two matching runs, an old run reappearing as attempt 2, cancellation racing completion and stale attempt 1 jobs. Assert running state changes appear within 15 s. Test stuck time just before and at the threshold. For L = 45,765 and N = 2,048 expect `bytes=43717-45764`. Cover empty, short, ignored and expired ranges.
- **UI tests.** Choose a workflow by keyboard, correct an invalid input, observe accepted then running, open a failed step and distinguish a missing tail from an empty one.
- **User.** Trigger and follow a manual workflow from the app only.

## Out of this milestone

- Editing workflows and configuring runners.

## Questions and risks

- A job tail can contain cleanup output after the failure. The M6 proof establishes byte access only.

## References

- [prd.md › Screens](../prd.md#screens)
