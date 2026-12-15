import assert from "node:assert/strict";
import test from "node:test";
import { applyFetched, loadStore, type ActionsRun, type InboxItem, type PullRequest } from "../store/store.ts";
import { issue } from "../test/fixtures.ts";
import {
  actedOn,
  focusAfter,
  inboxRows,
  keptSelection,
  openTarget,
  participants,
  reasonLabel,
  rowsOfStateKey,
  shownRows,
  snoozeChoices,
  subjectIcon,
  subjectLine,
  toggled,
  unreadCount,
  withDone,
  withRead,
  withVisibility,
  writeText,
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

test("reasons read as GitHub's lowercase words", () => {
  assert.equal(reasonLabel("review_requested"), "review requested");
  assert.equal(reasonLabel("ci_activity"), "ci activity");
  assert.equal(reasonLabel("author"), "author");
  assert.equal(reasonLabel("mention"), "mention");
  assert.equal(reasonLabel("run_failed"), "run failed");
  assert.equal(reasonLabel("security_alert"), "security alert");
});

test("done rows leave the store at once; unknown keys leave it alone", () => {
  const s = store([row("1", "2026-12-09T12:00:00Z"), row("2", "2026-12-09T11:00:00Z"), row("3", "2026-12-09T10:00:00Z")]);
  const done = withDone(s, ["1", "3"]);
  assert.deepEqual(inboxRows(done).map((r) => r.key), ["2"]);
  assert.equal(s.inbox.size, 3, "the old store is not changed");
  assert.equal(withDone(s, ["gone"]), s);
  assert.equal(unreadCount(done), 1);
});

test("a refused done says so", () => {
  assert.equal(writeText(row("1", "t", { write: { state: "DoneRejected", reason: "Not Found" } })), "Not marked done: Not Found");
  assert.equal(writeText(row("1", "t", { write: { state: "Rejected", reason: "Not Found" } })), "Not marked read: Not Found");
});

test("actions apply to the checked rows in list order, else to the focused row", () => {
  const rows = ["a", "b", "c"].map((k, i) => row(k, `2026-12-09T1${5 - i}:00:00Z`));
  assert.deepEqual(actedOn(rows, new Set(["c", "a"]), rows[1]).map((r) => r.key), ["a", "c"]);
  assert.deepEqual(actedOn(rows, new Set(), rows[1]).map((r) => r.key), ["b"]);
  assert.deepEqual(actedOn(rows, new Set(), undefined), []);
  const checked = toggled(toggled(new Set(), "a"), "b");
  assert.deepEqual([...checked].sort(), ["a", "b"]);
  assert.deepEqual([...toggled(checked, "a")], ["b"]);
  // A checked row that left the list is unchecked; an unchanged selection keeps its identity.
  assert.deepEqual([...keptSelection(checked, rows.slice(1))], ["b"]);
  assert.equal(keptSelection(checked, rows), checked);
});

const prTarget = (number: number): InboxItem["target"] => ({
  kind: "PullRequest",
  repo: "kuxyy/pard",
  repo_id: null,
  pr_id: `PR_${number}`,
  number,
});

function pr(number: number, extra: Partial<PullRequest> = {}): PullRequest {
  return {
    node_id: `PR_${number}`,
    repo: "kuxyy/pard",
    number,
    author: { login: "kuxyy", avatar_url: "a.png", is_bot: false },
    requested_reviewers: [],
    state: "open",
    is_draft: false,
    merged_at: null,
    ...extra,
  } as unknown as PullRequest;
}

const withSubjects = (rows: InboxItem[], prs: PullRequest[], runs: ActionsRun[] = []) =>
  loadStore({
    issues: [{ ...issue(1), state: "Closed", assignees: [{ login: "ana", avatar_url: "" }] }],
    project_items: [],
    projects: [],
    comments: [],
    inbox: rows,
    pull_requests: prs,
    actions_runs: runs,
  });

test("the subject icon follows the pull request's or issue's state in the store", () => {
  const s = withSubjects(
    [],
    [pr(1), pr(2, { is_draft: true }), pr(3, { state: "merged", merged_at: "2026-12-09T00:00:00Z" }), pr(4, { state: "closed" })],
  );
  const icon = (extra: Partial<InboxItem>) => subjectIcon(s, row("x", "t", extra));
  assert.deepEqual(icon({ target: prTarget(1) }), { kind: "pr", state: "open" });
  assert.deepEqual(icon({ target: prTarget(2) }), { kind: "pr", state: "draft" });
  assert.deepEqual(icon({ target: prTarget(3) }), { kind: "pr", state: "merged" });
  assert.deepEqual(icon({ target: prTarget(4) }), { kind: "pr", state: "closed" });
  assert.deepEqual(icon({ target: prTarget(9) }), { kind: "pr", state: "open" }, "not in the store: open");
  const issueTarget: InboxItem["target"] = { kind: "Issue", repo: "kuxyy/pard", repo_id: null, issue_id: null, number: 1 };
  assert.deepEqual(icon({ target: issueTarget }), { kind: "issue", state: "closed" });
  assert.deepEqual(icon({ reason: "ci_activity", title: "CI workflow run failed for staging branch" }), {
    kind: "check",
    tone: "failure",
  });
  assert.deepEqual(icon({ reason: "ci_activity", title: "CI workflow run succeeded for main" }), {
    kind: "check",
    tone: "success",
  });
  assert.deepEqual(icon({ source: "PullRequestCheck", reason: "check_failed" }), { kind: "check", tone: "failure" });
  assert.deepEqual(icon({ source: "ActionsRun", reason: "run_failed" }), { kind: "check", tone: "failure" });
  assert.deepEqual(icon({ source: "ActionsRun", reason: "run_stuck" }), { kind: "check", tone: "queued" });
  assert.deepEqual(icon({ source: "ReleaseDraft", reason: "release_draft" }), { kind: "release" });
  assert.deepEqual(icon({}), { kind: "other" });
});

test("the top line names the subject: a number, a run, a release, then the detail", () => {
  const run = { id: "61", repo: "kuxyy/pard", workflow_name: "CI", run_number: 61, actor_login: "kuxyy", actor_avatar_url: "k.png" };
  const s = withSubjects([], [], [run as unknown as ActionsRun]);
  const line = (extra: Partial<InboxItem>) => subjectLine(s, row("x", "t", extra));
  assert.equal(line({ target: prTarget(33) }), "#33");
  assert.equal(line({ target: { kind: "RunAttempt", repo: "kuxyy/pard", repo_id: null, run_id: "61", attempt: 1 } }), "– CI #61");
  assert.equal(line({ target: { kind: "RunAttempt", repo: "kuxyy/pard", repo_id: null, run_id: "70", attempt: 1 } }), "– Run #70");
  assert.equal(
    line({ target: { kind: "Release", repo: "kuxyy/pard", repo_id: null, release_id: "RE_1", tag_name: "v1.0.0" } }),
    "– v1.0.0",
  );
  assert.equal(line({ reason: "ci_activity" }), "– CI");
  assert.equal(line({ target: prTarget(7), detail: "test / unit" }), "#7 – test / unit");
  assert.equal(line({}), "");
});

test("the people come from the store: author and reviewers, assignees, a run's actor", () => {
  const run = { id: "61", repo: "kuxyy/pard", actor_login: "bot", actor_avatar_url: "b.png" };
  const s = withSubjects(
    [],
    [
      pr(5, {
        requested_reviewers: [
          { login: "ana", avatar_url: "ana.png", is_team: false },
          { login: "core", avatar_url: "", is_team: true },
          { login: "kuxyy", avatar_url: "a.png", is_team: false },
          { login: "bia", avatar_url: "", is_team: false },
          { login: "caio", avatar_url: "", is_team: false },
        ],
      }),
    ],
    [run as unknown as ActionsRun],
  );
  const people = (extra: Partial<InboxItem>) => participants(s, row("x", "t", extra)).map((p) => p.login);
  assert.deepEqual(people({ target: prTarget(5) }), ["kuxyy", "ana", "bia"], "no team, no repeat, at most 3");
  assert.deepEqual(people({ target: { kind: "Issue", repo: "kuxyy/pard", repo_id: null, issue_id: null, number: 1 } }), ["ana"]);
  assert.deepEqual(people({ target: { kind: "RunAttempt", repo: "kuxyy/pard", repo_id: null, run_id: "61", attempt: 1 } }), ["bot"]);
  assert.deepEqual(people({ target: prTarget(9) }), [], "not in the store: nobody");
  assert.deepEqual(people({}), []);
});
