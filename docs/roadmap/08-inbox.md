# Milestone 8: Inbox

- **Status:** Implemented, week of use pending
- **Depends on:** Milestone 7

## Goal

One place for what needs your attention now.

## Deliverables

- GitHub notifications and the app's own alerts.
- Read, snooze and mute (snooze and mute in `state.db`).

## Implementation contract

Apply the [shared contract](README.md#implementation-contracts-for-milestones-710) and [M6 findings](../api-proof.md#part-2).

### Inputs and identity

- Read GitHub threads for the account, including read threads, with paged `GET /notifications?all=true`. Use `If-None-Match`. Schedule the next focused poll after the greater of 60 s and the advertised `X-Poll-Interval`, including on 304. A check failure comes directly from M7 and never waits for this poll.
- Project threads and local alerts into rows with key, source, repository, reason, title, event time, unread flag and optional typed target. Sort newest first, then by key. Remote keys use thread ID. Local keys combine reason, subject ID and occurrence below. A replay updates the same row. Only combine sources when they identify the same occurrence. Retain the thread ID for remote actions.

| Source | Occurrence | Target |
|---|---|---|
| GitHub thread | Latest thread update, including mentions | Resolved subject if available |
| M7 | Agent PR opened, viewer review request or review received on the viewer's PR, keyed by PR opening or event ID | PR |
| M7 | Viewer or agent PR check enters failure, keyed by head OID and check attempt or rollup failure transition | PR checks |
| M9 | Failed or stuck run, once per reason and attempt | Run attempt |
| M10 | Draft first observed, once per release ID | Release |

Use the rollup transition as the initial failure when details are absent. Enrich that alert when contexts arrive. Repeated failing samples stay one occurrence. Recovery followed by another failure starts a new occurrence. Preserve occurrence identity across restarts. A `CheckSuite` with null URLs stays visible. Link only through known IDs.

### Actions and persistence

- Open by typed target. A missing destination keeps focus on the row. Opening and marking read are separate operations.
- Mark read takes the row key and observed revision. For a thread, queue the thread PATCH. A 205 settles the observed read without a body. Preserve a newer unread update arriving in flight. On rejection restore unread state. Local-only alerts store their read revision in `state.db`.
- Snooze takes a thread or local subject/reason key and a future UTC deadline. Hide until the injected clock reaches that deadline, including across restarts. Mute hides that key until unmuted, including later occurrences. Store both in `state.db`. Neither changes remote subscriptions or marks anything read. Mute wins over snooze. Expose hidden items for undo.

## How to check

- **Engine tests.** Return a 304 with a 120 s minimum, fail a viewer PR check just after a poll and assert a single visible alert within 60 s while focused. Exercise null URLs, replay, read/update races, 205, rejection, snooze expiry and mute after cache rebuild. Supply M9 and M10 transitions as fixtures.
- **UI tests.** Open, mark read, snooze, mute and undo by keyboard. When a row disappears focus the next row, then the previous one or the empty state.
- **User.** Work a week without opening GitHub's notifications page.

## Out of this milestone

- Custom notification rules.

## Questions and risks

- GitHub can change the minimum interval. Measure thread freshness separately from locally derived alerts.

## References

- [ADR-0003](../adr/0003-sqlite-cache-and-local-state.md)
