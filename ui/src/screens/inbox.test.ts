import assert from "node:assert/strict";
import test from "node:test";
import { applyFetched, loadStore, type ActionsRun, type InboxItem, type PullRequest } from "../store/store.ts";
import { issue } from "../test/fixtures.ts";
import {
  focusAfter,
  inboxRows,
  openTarget,
  reasonLabel,
  rowsOfStateKey,
  shownRows,
  snoozeChoices,
  unreadCount,
  withRead,
  withVisibility,
} from "./inbox.ts";

function row(key: string, time: string, extra: Partial<InboxItem> = {}): InboxItem {
  return {
    key,
    state_key: `thread:${key}`,
    thread_id: key,
    source: "GitHubThread",
    repo: "kuxyy/pard",
    repo_id: null,
    reason: "mention",
    title: `Thread ${key}`,
    detail: null,
    event_time: time,
    revision: time,
    unread: true,
    target: null,
    visibility: { kind: "Visible" },
    write: null,
    ...extra,
  };
}

const store = (rows: InboxItem[], issues = [issue(1)]) =>
  loadStore({ issues, project_items: [], projects: [], comments: [], inbox: rows });

test("rows come newest first, then by key", () => {
  const s = store([
    row("b", "2026-12-09T10:00:00Z"),
    row("c", "2026-12-09T12:00:00Z"),
    row("a", "2026-12-09T10:00:00Z"),
  ]);
  assert.deepEqual(inboxRows(s).map((r) => r.key), ["c", "a", "b"]);
});

test("hidden rows are listed apart, for undo, and are not counted as unread", () => {
  const s = store([
    row("1", "2026-12-09T12:00:00Z"),
    row("2", "2026-12-09T11:00:00Z", { visibility: { kind: "Muted" } }),
    row("3", "2026-12-09T10:00:00Z", { visibility: { kind: "Snoozed", until: "2026-12-10T09:00:00Z" } }),
    row("4", "2026-12-09T09:00:00Z", { unread: false }),
  ]);
  assert.deepEqual(shownRows(s, false).map((r) => r.key), ["1", "4"]);
  assert.deepEqual(shownRows(s, true).map((r) => r.key), ["2", "3"]);
  assert.equal(unreadCount(s), 1);
});

test("focus goes to the next row that stays, then the previous, then nowhere", () => {
  const rows = ["a", "b", "c"].map((k, i) => row(k, `2026-12-09T1${5 - i}:00:00Z`));
  assert.equal(focusAfter(rows, "b", new Set(["b"])), "c");
  assert.equal(focusAfter(rows, "c", new Set(["c"])), "b");
  assert.equal(focusAfter(rows, "a", new Set(["a", "b"])), "c");
  assert.equal(focusAfter(rows, "a", new Set(["a", "b", "c"])), null);
});

test("snooze and mute reach every occurrence of the same state key", () => {
  const s = store([
    row("alert:1", "2026-12-09T12:00:00Z", { state_key: "local:check_failed:PR_1" }),
    row("alert:2", "2026-12-09T11:00:00Z", { state_key: "local:check_failed:PR_1" }),
    row("other", "2026-12-09T10:00:00Z"),
  ]);
  assert.deepEqual([...rowsOfStateKey(s, "local:check_failed:PR_1")].sort(), ["alert:1", "alert:2"]);
  const muted = withVisibility(s, "local:check_failed:PR_1", { kind: "Muted" });
  assert.deepEqual(shownRows(muted, false).map((r) => r.key), ["other"]);
  assert.equal(s.inbox.get("alert:1")?.visibility.kind, "Visible", "the old store is not changed");
  assert.equal(withVisibility(s, "nobody", { kind: "Muted" }), s);
});

test("reading a row shows it read at once and leaves a read row alone", () => {
  const s = store([row("1", "2026-12-09T12:00:00Z")]);
  const read = withRead(s, "1");
  assert.equal(read.inbox.get("1")?.unread, false);
  assert.equal(withRead(read, "1"), read);
  assert.equal(withRead(s, "gone"), s);
});

test("opening follows the typed target; a missing destination says why", () => {
  const s = store([]);
  const issueTarget = (number: number): InboxItem["target"] => ({
    kind: "Issue",
    repo: "kuxyy/pard",
    repo_id: null,
    issue_id: null,
    number,
  });
  assert.deepEqual(openTarget(s, row("1", "t", { target: issueTarget(1) })), { kind: "issue", key: "kuxyy/pard#1" });
  assert.deepEqual(openTarget(s, row("1", "t", { target: issueTarget(9) })), {
    kind: "unavailable",
    text: "kuxyy/pard#9 is not in your chosen sources.",
  });
  assert.equal(openTarget(s, row("1", "t")).kind, "unavailable");
});

test("a PR alert opens the PR, a check alert its checks, a run alert the run at its attempt", () => {
  const s = loadStore({
    issues: [],
    project_items: [],
    projects: [],
    comments: [],
    pull_requests: [{ node_id: "PR_7", repo: "kuxyy/pard", number: 7 } as unknown as PullRequest],
    actions_runs: [{ id: "77", repo: "kuxyy/pard", attempt: 3 } as unknown as ActionsRun],
  });
  const prTarget = (number: number): InboxItem["target"] => ({
    kind: "PullRequest",
    repo: "kuxyy/pard",
    repo_id: null,
    pr_id: `PR_${number}`,
    number,
  });
  const checksTarget: InboxItem["target"] = {
    kind: "PullRequestChecks",
    repo: "kuxyy/pard",
    repo_id: null,
    pr_id: "PR_7",
    number: 7,
    head_oid: "abc",
    check_id: "check_run:555",
    job_id: "555",
  };
  const runTarget = (runId: string): InboxItem["target"] => ({
    kind: "RunAttempt",
    repo: "kuxyy/pard",
    repo_id: null,
    run_id: runId,
    attempt: 2,
  });
  assert.deepEqual(openTarget(s, row("1", "t", { target: prTarget(7) })), { kind: "pr", key: "kuxyy/pard#7", checks: false });
  assert.deepEqual(openTarget(s, row("1", "t", { target: checksTarget })), { kind: "pr", key: "kuxyy/pard#7", checks: true });
  // The alert's attempt, not the run's latest one.
  assert.deepEqual(openTarget(s, row("1", "t", { target: runTarget("77") })), {
    kind: "run",
    repo: "kuxyy/pard",
    runKey: "kuxyy/pard:77",
    attempt: 2,
  });
  assert.deepEqual(openTarget(s, row("1", "t", { target: prTarget(8) })), {
    kind: "unavailable",
    text: "kuxyy/pard#8 is not in your chosen sources.",
  });
  assert.deepEqual(openTarget(s, row("1", "t", { target: runTarget("78") })), {
    kind: "unavailable",
    text: "Run 78 (attempt 2) of kuxyy/pard is not in your chosen sources.",
  });
});

test("a release target opens that release; a release the store lacks says why", () => {
  const draft = {
    node_id: "RE_2",
    database_id: "2",
    repo: "kuxyy/pard",
    tag_name: "v2.0.0",
    target_commitish: "main",
    name: "v2",
    body: "",
    draft: true,
    prerelease: false,
    author_login: "kuxyy",
    author_avatar_url: "",
    created_at: "2026-12-10T00:00:00Z",
    published_at: null,
    updated_at: "2026-12-10T00:00:00Z",
    html_url: "",
    write: null,
  };
  const s = loadStore({ issues: [], project_items: [], projects: [], comments: [], releases: [draft] });
  const releaseTarget = (releaseId: string): InboxItem["target"] => ({
    kind: "Release",
    repo: "kuxyy/pard",
    repo_id: null,
    release_id: releaseId,
    tag_name: "v2.0.0",
  });
  assert.deepEqual(openTarget(s, row("1", "t", { target: releaseTarget("RE_2") })), {
    kind: "release",
    repo: "kuxyy/pard",
    releaseId: "RE_2",
  });
  assert.deepEqual(openTarget(s, row("1", "t", { target: releaseTarget("RE_9") })), {
    kind: "unavailable",
    text: "Release v2.0.0 of kuxyy/pard is not in your chosen sources.",
  });
});

test("snooze choices are all in the future and in order", () => {
  const now = new Date(2026, 11, 12, 15, 30).getTime(); // a Saturday
  const choices = snoozeChoices(now);
  assert.deepEqual(choices.map((c) => c.label), ["In 1 hour", "Tomorrow, 9:00", "Next Monday, 9:00"]);
  assert.equal(choices[0]?.untilMs, now + 3_600_000);
  assert.equal(new Date(choices[1]?.untilMs ?? 0).getDate(), 13);
  assert.equal(new Date(choices[2]?.untilMs ?? 0).getDay(), 1);
  assert.equal(new Date(choices[2]?.untilMs ?? 0).getDate(), 14);
  // On a Monday, next Monday is a week away.
  const monday = new Date(2026, 11, 14, 8, 0).getTime();
  assert.equal(new Date(snoozeChoices(monday)[2]?.untilMs ?? 0).getDate(), 21);
});

test("a fetched Inbox row replaces its copy and an absent one is dropped", () => {
  const s = store([row("1", "2026-12-09T12:00:00Z"), row("2", "2026-12-09T11:00:00Z")]);
  const after = applyFetched(s, "Inbox", ["1", "2"], {
    issues: [],
    project_items: [],
    projects: [],
    comments: [],
    inbox: [row("1", "2026-12-09T13:00:00Z", { title: "Updated" })],
  });
  assert.deepEqual(inboxRows(after).map((r) => [r.key, r.title]), [["1", "Updated"]]);
  assert.equal(after.issues, s.issues, "Inbox rows do not touch the issues");
});

test("reasons read as words", () => {
  assert.equal(reasonLabel("review_requested"), "Review requested");
  assert.equal(reasonLabel("security_alert"), "security alert");
});
