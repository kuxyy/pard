import { expect, test, type Page } from "@playwright/test";
import { answer, AVATAR, byArg, calls, EMPTY_SNAPSHOT, failure, inboxView, issueView, mockIpc, snap, tokenRgb } from "./tauri-mock.ts";
import { expectHint } from "./tooltip.ts";

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

const issueTarget = (number: number) => ({ kind: "Issue", repo: "kuxyy/pard", repo_id: null, issue_id: null, number });

// Newest first: review (12:00), check (11:00), mention (10:00), run (09:00).
const ROWS = [
  inboxView("201", "Fix the sync loop", "2026-12-09T10:00:00Z", { target: issueTarget(1) }),
  inboxView("alert:check_failed:PR_7:abc:1", "Sync status bar", "2026-12-09T11:00:00Z", {
    state_key: "local:check_failed:PR_7",
    thread_id: null,
    source: "PullRequestCheck",
    reason: "check_failed",
    detail: "test / unit",
  }),
  inboxView("202", "Review the Inbox", "2026-12-09T12:00:00Z", { reason: "review_requested", target: issueTarget(9) }),
  inboxView("alert:run_failed:RUN_1:1", "CI", "2026-12-09T09:00:00Z", {
    state_key: "local:run_failed:RUN_1",
    thread_id: null,
    source: "ActionsRun",
    reason: "run_failed",
    unread: false,
  }),
];

async function openInbox(page: Page, rows: unknown[] = ROWS, more: Record<string, unknown> = {}) {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    available_sources: { repos: [] },
    set_sources: null,
    sign_out: null,
    snapshot: { ...EMPTY_SNAPSHOT, issues: [issueView(1, "Fix the sync loop")], inbox: rows, ...more },
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeVisible();
  await page.keyboard.press("g");
  await page.keyboard.press("n");
  await expect(inbox(page)).toBeFocused();
}

const inbox = (page: Page) => page.getByRole("listbox", { name: "Inbox" });
const keys = (page: Page) =>
  page.locator(".inbox-list .inbox-row").evaluateAll((rows) => rows.map((r) => r.getAttribute("data-key")));
const active = (page: Page) => page.locator(".inbox-row.active").getAttribute("data-key");

test("G N shows the Inbox newest first; J moves and U marks the focused row read", async ({ page }) => {
  await openInbox(page);
  await expect.poll(() => keys(page)).toEqual(["202", "alert:check_failed:PR_7:abc:1", "201", "alert:run_failed:RUN_1:1"]);
  await expect(page.getByText("3 unread")).toBeVisible();
  expect(await active(page)).toBe("202");

  await page.keyboard.press("j");
  expect(await active(page)).toBe("alert:check_failed:PR_7:abc:1");
  await page.keyboard.press("u");
  await expect(page.locator(".inbox-row.active")).not.toHaveClass(/unread/);
  await expect(page.getByText("2 unread")).toBeVisible();
  expect((await calls(page, "mark_inbox_read")).map((c) => c.args)).toEqual([
    { key: "alert:check_failed:PR_7:abc:1", observedRevision: "2026-12-09T11:00:00Z" },
  ]);
  await expect(inbox(page)).toBeFocused();
});

test("a refused read comes back unread and says why", async ({ page }) => {
  await openInbox(page);
  await answer(page, "mark_inbox_read", failure("GitHub refused the read"));
  await answer(page, "fetch", { ...EMPTY_SNAPSHOT, inbox: [ROWS[2]] });
  await page.keyboard.press("u");
  await expect(page.getByRole("status").filter({ hasText: "GitHub refused the read" })).toBeVisible();
  await expect(page.locator(".inbox-row.active")).toHaveClass(/unread/);
  expect((await calls(page, "fetch")).map((c) => c.args)).toContainEqual({ entity: "Inbox", ids: ["202"] });
});

test("H snoozes: the row leaves, focus goes to the next row, and Z brings it back", async ({ page }) => {
  await openInbox(page);
  await page.keyboard.press("h");
  const menu = page.getByRole("menu", { name: "Snooze until" });
  await expect(menu).toBeFocused();
  await page.keyboard.press("j");
  await page.keyboard.press("Enter");
  await expect(menu).toBeHidden();
  await expect.poll(() => keys(page)).toEqual(["alert:check_failed:PR_7:abc:1", "201", "alert:run_failed:RUN_1:1"]);
  expect(await active(page)).toBe("alert:check_failed:PR_7:abc:1");
  await expect(inbox(page)).toBeFocused();
  const [snooze] = await calls(page, "snooze_inbox");
  const { stateKey, untilMs } = snooze?.args as { stateKey: string; untilMs: number };
  expect(stateKey).toBe("thread:202");
  expect(untilMs).toBeGreaterThan(Date.now());

  await page.keyboard.press("z");
  await expect.poll(() => keys(page)).toEqual(["202", "alert:check_failed:PR_7:abc:1", "201", "alert:run_failed:RUN_1:1"]);
  expect(await active(page)).toBe("202");
  expect((await calls(page, "unsnooze_inbox")).map((c) => c.args)).toEqual([{ stateKey: "thread:202" }]);
});

test("M mutes; the last row hands focus back, then the empty state; Shift+H shows and unmutes", async ({ page }) => {
  await openInbox(page, [ROWS[0], ROWS[1], ROWS[2]]);
  await page.keyboard.press("End");
  expect(await active(page)).toBe("201");
  await page.keyboard.press("m");
  await expect.poll(() => keys(page)).toEqual(["202", "alert:check_failed:PR_7:abc:1"]);
  // The previous row, not the first one.
  expect(await active(page)).toBe("alert:check_failed:PR_7:abc:1");
  expect((await calls(page, "mute_inbox")).map((c) => c.args)).toEqual([{ stateKey: "thread:201" }]);

  await page.keyboard.press("m");
  expect(await active(page)).toBe("202");
  await page.keyboard.press("m");
  await expect(page.getByRole("region", { name: "Nothing needs you" })).toBeVisible();
  await expect(inbox(page)).toBeFocused();

  await page.keyboard.press("Shift+H");
  const hidden = page.getByRole("listbox", { name: "Hidden Inbox items" });
  await expect(hidden).toBeFocused();
  await expect(hidden.getByRole("option")).toHaveCount(3);
  await expect(hidden.getByRole("option").first()).toHaveAccessibleDescription(/Muted/);
  await page.keyboard.press("m");
  expect((await calls(page, "unmute_inbox")).map((c) => c.args)).toEqual([{ stateKey: "thread:202" }]);
  await expect(hidden.getByRole("option")).toHaveCount(2);
  await page.keyboard.press("Shift+H");
  await expect.poll(() => keys(page)).toEqual(["202"]);
});

test("Enter opens an issue target; a missing destination keeps focus on the row", async ({ page }) => {
  await openInbox(page);
  // 202 points at kuxyy/pard#9, which is not in the chosen sources.
  await page.keyboard.press("Enter");
  await expect(page.getByRole("status").filter({ hasText: "kuxyy/pard#9 is not in your chosen sources." })).toBeVisible();
  expect(await active(page)).toBe("202");
  await expect(inbox(page)).toBeFocused();

  // The check alert has no target.
  await page.keyboard.press("j");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("status").filter({ hasText: "nothing to open" })).toBeVisible();
  expect(await active(page)).toBe("alert:check_failed:PR_7:abc:1");

  await page.keyboard.press("j");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("region", { name: "Issue kuxyy/pard#1" })).toBeVisible();
  expect(await calls(page, "mark_inbox_read")).toEqual([]);
});

function releaseView(nodeId: string, repo: string, tag: string, name: string, draft: boolean) {
  return {
    node_id: nodeId,
    database_id: nodeId.replace("RE_", ""),
    repo,
    tag_name: tag,
    target_commitish: "main",
    name,
    body: "",
    draft,
    prerelease: false,
    author_login: "kuxyy",
    author_avatar_url: "",
    created_at: "2026-12-10T00:00:00Z",
    published_at: draft ? null : "2026-12-10T00:00:00Z",
    updated_at: "2026-12-10T00:00:00Z",
    html_url: "",
    write: null,
  };
}

test("Enter on a draft release alert opens Releases on that release, in its repository", async ({ page }) => {
  const draftAlert = (releaseId: string, repo: string, tag: string, at: string) =>
    inboxView(`alert:release_draft:${releaseId}:observed`, `Draft ${tag}`, at, {
      state_key: `local:release_draft:${releaseId}`,
      thread_id: null,
      source: "ReleaseDraft",
      reason: "release_draft",
      repo,
      target: { kind: "Release", repo, repo_id: null, release_id: releaseId, tag_name: tag },
    });
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard", "kuxyy/other"] },
    available_sources: { repos: [] },
    set_sources: null,
    sign_out: null,
    snapshot: {
      ...EMPTY_SNAPSHOT,
      releases: [
        releaseView("RE_1", "kuxyy/pard", "v1.0.0", "Stable one", false),
        releaseView("RE_2", "kuxyy/other", "v0.1.0", "First draft", true),
        releaseView("RE_3", "kuxyy/other", "v0.2.0", "Second draft", true),
      ],
      inbox: [
        draftAlert("RE_3", "kuxyy/other", "v0.2.0", "2026-12-10T12:00:00Z"),
        draftAlert("RE_9", "kuxyy/other", "v0.9.0", "2026-12-10T11:00:00Z"),
      ],
    },
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeVisible();
  await page.keyboard.press("g");
  await page.keyboard.press("n");
  await expect(inbox(page)).toBeFocused();

  // RE_9 is not in the store: focus stays on the row and the reason is said.
  await page.keyboard.press("j");
  await page.keyboard.press("Enter");
  await expect(
    page.getByRole("status").filter({ hasText: "Release v0.9.0 of kuxyy/other is not in your chosen sources." }),
  ).toBeVisible();
  await expect(inbox(page)).toBeFocused();

  // RE_3 is the second release of the second repository.
  await page.keyboard.press("k");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("region", { name: "Releases" })).toBeVisible();
  const selected = page.getByRole("listbox", { name: "Releases and tags" }).getByRole("option", { selected: true });
  await expect(selected).toHaveCount(1);
  await expect(selected).toContainText("Second draft");
  await expect(selected).toBeFocused();
  expect(await calls(page, "mark_inbox_read")).toEqual([]);
});

test("Enter on a check alert opens the PR on its checks; on a run alert, the run at the alert's attempt", async ({ page }) => {
  const pr = {
    node_id: "PR_7",
    repo: "kuxyy/pard",
    repo_id: "R_pard",
    number: 7,
    title: "Agent PR",
    author: { login: "codex-bot", avatar_url: "", is_bot: true },
    labels: [],
    state: "open",
    is_draft: false,
    head_oid: "abc0000",
    head_ref_name: "agent/pr-7",
    head_ref_id: "REF_7",
    head_repo: "kuxyy/pard",
    head_repo_id: "R_pard",
    base_ref_name: "main",
    is_head_default_branch: false,
    head_branch_deleted: false,
    default_merge_method: "Squash",
    review_decision: "review_required",
    requested_reviewers: [],
    check_rollup: "failure",
    merge_eligibility: "mergeable",
    group: "ChecksFailed",
    closing_issue_ids: [],
    url: "https://github.com/kuxyy/pard/pull/7",
    created_at: "2026-12-12T10:00:00Z",
    updated_at: "2026-12-12T11:00:00Z",
    merged_at: null,
    closed_at: null,
    body: "",
    write: null,
  };
  const run = {
    id: "300",
    node_id: "WFR_300",
    repo: "kuxyy/pard",
    workflow_id: "10",
    workflow_name: "CI",
    name: "CI",
    run_number: 300,
    attempt: 3,
    status: "completed",
    conclusion: "failure",
    head_sha: "abc0000",
    head_branch: "main",
    event: "push",
    actor_login: "kuxyy",
    actor_avatar_url: "",
    html_url: "",
    created_at: "2026-12-12T10:00:00Z",
    started_at: "2026-12-12T10:00:00Z",
    updated_at: "2026-12-12T10:05:00Z",
    completed_at: "2026-12-12T10:05:00Z",
    last_transition_at: null,
    last_active_observed_at: null,
  };
  const checkAlert = inboxView("alert:check_failed:PR_7:abc0000:1", "Agent PR", "2026-12-12T12:00:00Z", {
    state_key: "local:check_failed:PR_7",
    thread_id: null,
    source: "PullRequestCheck",
    reason: "check_failed",
    target: {
      kind: "PullRequestChecks",
      repo: "kuxyy/pard",
      repo_id: null,
      pr_id: "PR_7",
      number: 7,
      head_oid: "abc0000",
      check_id: "check_run:555",
      job_id: "555",
    },
  });
  const runAlert = inboxView("alert:run_failed:300:attempt-2", "CI", "2026-12-12T11:00:00Z", {
    state_key: "local:run_failed:kuxyy/pard:300",
    thread_id: null,
    source: "ActionsRun",
    reason: "run_failed",
    target: { kind: "RunAttempt", repo: "kuxyy/pard", repo_id: null, run_id: "300", attempt: 2 },
  });
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    available_sources: { repos: [] },
    set_sources: null,
    sign_out: null,
    snapshot: {
      ...EMPTY_SNAPSHOT,
      issues: [issueView(1, "Fix the sync loop")],
      inbox: [checkAlert, runAlert],
      pull_requests: [pr],
      actions_runs: [run],
    },
    fetch: EMPTY_SNAPSHOT,
    pr_detail: {
      summary: pr,
      body: "",
      reviews: [],
      comments: [],
      timeline: [],
      files: [],
      checks: [],
      load_states: {},
    },
    actions_request_run_detail: 1,
    actions_run_detail: { repo: "kuxyy/pard", run_id: "300", attempt: 2, run: null, jobs: [], jobs_read: { state: "complete" }, log_job_id: null, log_tail: null },
  });
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeVisible();
  await page.keyboard.press("g");
  await page.keyboard.press("n");
  await expect(inbox(page)).toBeFocused();

  // The check alert lands on the PR's checks, with the keys there.
  await page.keyboard.press("Enter");
  await expect(page.getByRole("region", { name: "Pull request kuxyy/pard#7" })).toBeVisible();
  await expect(page.getByRole("region", { name: "Checks" })).toBeFocused();

  // Back to the Inbox; the run alert opens attempt 2 of the run, not its latest attempt 3.
  await page.keyboard.press("g");
  await page.keyboard.press("n");
  await expect(inbox(page)).toBeFocused();
  await page.keyboard.press("j");
  expect(await active(page)).toBe("alert:run_failed:300:attempt-2");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("region", { name: "Run detail" })).toBeFocused();
  await expect(page.getByRole("combobox", { name: "Attempt" })).toHaveAttribute("data-value", "2");
  await expect
    .poll(async () => (await calls(page, "actions_request_run_detail")).map((c) => c.args))
    .toContainEqual({ repo: "kuxyy/pard", runId: "300", attempt: 2 });
});

test("the snooze menu names its active choice, and a cut title is readable on hover", async ({ page }) => {
  const long = "Investigate why the background sync loop keeps re-reading the Project items after a confirmed write";
  // Narrow enough to cut the title off.
  await page.setViewportSize({ width: 800, height: 700 });
  await openInbox(page, [inboxView("301", long, "2026-12-09T12:00:00Z")]);
  await expectHint(page, page.locator(".inbox-row .inbox-title").first(), long);

  await page.keyboard.press("h");
  const menu = page.getByRole("menu", { name: "Snooze until" });
  await expect(menu).toBeFocused();
  const activeChoice = async () => {
    const id = await menu.getAttribute("aria-activedescendant");
    return id === null ? null : page.locator(`[id="${id}"]`).textContent();
  };
  await expect.poll(activeChoice).toBe("In 1 hour");
  await page.keyboard.press("j");
  await expect.poll(activeChoice).toBe("Tomorrow, 9:00");
});

test.describe("snooze deadlines on a fixed clock in São Paulo", () => {
  test.use({ timezoneId: "America/Sao_Paulo" });

  // Saturday 23:59 in São Paulo is already Sunday 02:59 in UTC: deadlines must follow local time.
  const NOW = Date.parse("2026-12-12T23:59:00-03:00");

  for (const [down, label, until] of [
    [0, "In 1 hour", NOW + 3_600_000],
    [1, "Tomorrow, 9:00", Date.parse("2026-12-13T09:00:00-03:00")],
    [2, "Next Monday, 9:00", Date.parse("2026-12-14T09:00:00-03:00")],
  ] as const) {
    test(`${label} snoozes until its exact local deadline`, async ({ page }) => {
      await page.clock.setFixedTime(NOW);
      await openInbox(page);
      await page.keyboard.press("h");
      const menu = page.getByRole("menu", { name: "Snooze until" });
      await expect(menu).toBeFocused();
      for (let i = 0; i < down; i++) await page.keyboard.press("j");
      await page.keyboard.press("Enter");
      await expect(menu).toBeHidden();
      expect((await calls(page, "snooze_inbox")).map((c) => c.args)).toEqual([
        { stateKey: "thread:202", untilMs: until },
      ]);
    });
  }
});

function prSummary(number: number, extra: Record<string, unknown> = {}) {
  return {
    node_id: `PR_${number}`,
    repo: "kuxyy/pard",
    repo_id: "R_pard",
    number,
    title: `PR ${number}`,
    author: { login: "kuxyy", avatar_url: AVATAR, is_bot: false },
    labels: [],
    state: "open",
    is_draft: false,
    head_oid: "abc0000",
    head_ref_name: `branch-${number}`,
    head_ref_id: null,
    head_repo: "kuxyy/pard",
    head_repo_id: "R_pard",
    base_ref_name: "main",
    is_head_default_branch: false,
    head_branch_deleted: false,
    default_merge_method: "Squash",
    review_decision: "review_required",
    requested_reviewers: [{ login: "ana", avatar_url: "", is_team: false }],
    check_rollup: "success",
    merge_eligibility: "mergeable",
    group: null,
    closing_issue_ids: [],
    url: "",
    created_at: "2026-12-09T10:00:00Z",
    updated_at: "2026-12-09T12:00:00Z",
    merged_at: null,
    closed_at: null,
    write: null,
    ...extra,
  };
}

const prTarget = (number: number) => ({ kind: "PullRequest", repo: "kuxyy/pard", repo_id: null, pr_id: `PR_${number}`, number });

test("rows follow GitHub Notifications' columns: dot, checkbox, state icon, repository and title, reason, people, age", async ({
  page,
}) => {
  await page.clock.setFixedTime(Date.parse("2026-12-09T13:00:00Z"));
  await openInbox(
    page,
    [
      inboxView("33", "DEV-355: rules enforced by locks", "2026-12-09T12:00:00Z", { reason: "author", target: prTarget(33) }),
      inboxView("61", "CI workflow run failed for staging branch", "2026-12-08T19:00:00Z", { reason: "ci_activity", unread: false }),
    ],
    { pull_requests: [prSummary(33, { state: "merged", merged_at: "2026-12-09T11:00:00Z" })] },
  );
  const pr = page.locator('.inbox-row[data-key="33"]');
  const ci = page.locator('.inbox-row[data-key="61"]');
  await expect(pr).toHaveClass(/unread/);
  await expect(ci).not.toHaveClass(/unread/);
  await expect(pr.locator(".inbox-icon .pr-state-merged")).toBeVisible();
  // A merged PR is purple, as on GitHub: the theme's `pr/merged`, never the orange accent.
  const merged = await tokenRgb(page, "--pr-merged");
  expect(merged).not.toBe(await tokenRgb(page, "--accent"));
  expect(merged).not.toBe(await tokenRgb(page, "--status-done"));
  await expect(pr.locator(".inbox-icon .pr-state-merged")).toHaveCSS("color", merged);
  await expect(ci.locator(".inbox-icon .check-failed")).toBeVisible();
  await expect(pr.locator(".inbox-subject")).toHaveText("kuxyy/pard #33");
  await expect(ci.locator(".inbox-subject")).toHaveText("kuxyy/pard – CI");
  await expect(pr.locator(".inbox-title")).toHaveText("DEV-355: rules enforced by locks");
  await expect(pr.locator(".inbox-reason")).toHaveText("author");
  await expect(ci.locator(".inbox-reason")).toHaveText("ci activity");
  await expect(pr.locator(".inbox-people .avatar")).toHaveCount(2);
  await expect(ci.locator(".inbox-people .avatar")).toHaveCount(0);
  await expect(ci.locator(".inbox-age")).toHaveText("18 hours ago");

  // Left to right, as on GitHub; every row's columns line up.
  const columns = [".inbox-dot", ".inbox-check", ".inbox-icon", ".inbox-text", ".inbox-reason", ".inbox-people", ".inbox-when"];
  const lefts = async (row: typeof pr) =>
    Promise.all(columns.map(async (c) => (await row.locator(c).boundingBox())?.x ?? -1));
  const prLefts = await lefts(pr);
  expect([...prLefts].sort((a, b) => a - b)).toEqual(prLefts);
  expect(await lefts(ci)).toEqual(prLefts);

  // Hover shows the quick actions in the age's place; the age's tooltip has the full time.
  await ci.hover();
  await expect(ci.getByRole("button", { name: "Done" })).toBeVisible();
  await expect(ci.getByRole("button", { name: "Mark read" })).toHaveCount(0);
  await expect(ci.locator(".inbox-age")).toBeHidden();
  await snap(page, "test-results/inbox-columns.png");
});

test("E marks the focused row done: it leaves at once and the focus goes to the next row", async ({ page }) => {
  await openInbox(page);
  expect(await active(page)).toBe("202");
  await page.keyboard.press("e");
  await expect.poll(() => keys(page)).toEqual(["alert:check_failed:PR_7:abc:1", "201", "alert:run_failed:RUN_1:1"]);
  expect(await active(page)).toBe("alert:check_failed:PR_7:abc:1");
  await expect(page.getByText("2 unread")).toBeVisible();
  expect((await calls(page, "mark_inbox_done")).map((c) => c.args)).toEqual([
    { key: "202", observedRevision: "2026-12-09T12:00:00Z" },
  ]);
  await expect(inbox(page)).toBeFocused();
});

test("the Done button on a hovered row marks that row done", async ({ page }) => {
  await openInbox(page);
  const row = page.locator('.inbox-row[data-key="201"]');
  await row.hover();
  await row.getByRole("button", { name: "Done" }).click();
  await expect.poll(() => keys(page)).toEqual(["202", "alert:check_failed:PR_7:abc:1", "alert:run_failed:RUN_1:1"]);
  expect((await calls(page, "mark_inbox_done")).map((c) => c.args)).toEqual([
    { key: "201", observedRevision: "2026-12-09T10:00:00Z" },
  ]);
  await expect(inbox(page)).toBeFocused();
});

test("X checks rows; the bar's Done marks every checked row done and Clear unchecks", async ({ page }) => {
  await openInbox(page);
  await page.keyboard.press("x");
  await page.keyboard.press("j");
  await page.keyboard.press("j");
  await page.keyboard.press("x");
  const bar = page.getByRole("toolbar", { name: "Checked rows" });
  await expect(bar.getByText("2 selected")).toBeVisible();
  await expect(page.locator(".inbox-row.checked")).toHaveCount(2);
  // Only a selection is tinted: the keyboard's row and the cursor's are neutral.
  const highlight = (key: string) =>
    page.locator(`.inbox-row[data-key="${key}"]`).evaluate((row) => getComputedStyle(row, "::before").backgroundColor);
  await page.keyboard.press("j");
  await page.mouse.move(0, 0);
  expect(await highlight("alert:run_failed:RUN_1:1")).toBe(await tokenRgb(page, "--bg-active"));
  // The tint rests dim and, with the pointer gone, dims back over --duration-glow: wait for it.
  await expect.poll(async () => highlight("202")).toBe(await tokenRgb(page, "--bg-selected-rest"));
  await page.locator('.inbox-row[data-key="alert:check_failed:PR_7:abc:1"]').hover();
  expect(await highlight("alert:check_failed:PR_7:abc:1")).toBe(await tokenRgb(page, "--bg-hover"));
  await snap(page, test.info().outputPath("inbox-checked.png"));

  // Clear, then check again with the mouse.
  await bar.getByRole("button", { name: "Clear" }).click();
  await expect(bar).toBeHidden();
  await page.getByRole("checkbox", { name: "Select “Review the Inbox”" }).check();
  await page.getByRole("checkbox", { name: "Select “Fix the sync loop”" }).check();
  await expect(bar.getByText("2 selected")).toBeVisible();

  await bar.getByRole("button", { name: "Done" }).click();
  await expect.poll(() => keys(page)).toEqual(["alert:check_failed:PR_7:abc:1", "alert:run_failed:RUN_1:1"]);
  await expect(bar).toBeHidden();
  expect((await calls(page, "mark_inbox_done")).map((c) => c.args)).toEqual([
    { key: "202", observedRevision: "2026-12-09T12:00:00Z" },
    { key: "201", observedRevision: "2026-12-09T10:00:00Z" },
  ]);
});

test("Select all checks every row, and E marks them all done", async ({ page }) => {
  await openInbox(page);
  // The control is there before anything is checked.
  await page.getByRole("checkbox", { name: "Select all" }).check();
  const bar = page.getByRole("toolbar", { name: "Checked rows" });
  await expect(bar.getByText("4 selected")).toBeVisible();
  await inbox(page).focus();
  await page.keyboard.press("e");
  await expect(page.getByRole("region", { name: "Nothing needs you" })).toBeVisible();
  expect(await calls(page, "mark_inbox_done")).toHaveLength(4);
});

test("Ctrl+A selects every row, the control unselects them, and its tooltip names the shortcut", async ({ page }) => {
  await openInbox(page);
  const bar = page.getByRole("toolbar", { name: "Checked rows" });
  await page.keyboard.press("Control+a");
  await expect(bar.getByText("4 selected")).toBeVisible();
  await expect(page.locator(".inbox-row.checked")).toHaveCount(4);
  const all = page.getByRole("checkbox", { name: "Select all" });
  await expect(all).toBeChecked();
  await all.uncheck();
  await expect(bar).toBeHidden();
  await expectHint(page, page.locator(".inbox-select-all"), /Select all\s*(Ctrl|Mod|Cmd)?\s*A/i);
});

test("Shift+J and Shift+K extend a range from the anchor and shrink it back", async ({ page }) => {
  await openInbox(page);
  const bar = page.getByRole("toolbar", { name: "Checked rows" });
  await page.keyboard.press("j");
  await page.keyboard.press("Shift+J");
  await page.keyboard.press("Shift+J");
  await expect(bar.getByText("3 selected")).toBeVisible();
  expect(await active(page)).toBe("alert:run_failed:RUN_1:1");
  await page.keyboard.press("Shift+K");
  await expect(bar.getByText("2 selected")).toBeVisible();
  await expect(page.locator(".inbox-row.checked")).toHaveCount(2);
  await page.keyboard.press("Shift+K");
  await expect(bar.getByText("1 selected")).toBeVisible();
  // The range goes up past the anchor too.
  await page.keyboard.press("Shift+K");
  await expect(bar.getByText("2 selected")).toBeVisible();
  await expect
    .poll(() => page.locator(".inbox-row.checked").evaluateAll((r) => r.map((x) => x.getAttribute("data-key"))))
    .toEqual(["202", "alert:check_failed:PR_7:abc:1"]);
});

test("Shift+ArrowDown and Shift+ArrowUp extend the range like Shift+J and Shift+K", async ({ page }) => {
  await openInbox(page);
  const bar = page.getByRole("toolbar", { name: "Checked rows" });
  await page.keyboard.press("Shift+ArrowDown");
  await page.keyboard.press("Shift+ArrowDown");
  await expect(bar.getByText("3 selected")).toBeVisible();
  await page.keyboard.press("Shift+ArrowUp");
  await expect(bar.getByText("2 selected")).toBeVisible();
  expect(await active(page)).toBe("alert:check_failed:PR_7:abc:1");
});

test("Shift+click on a row or a checkbox checks the range from the anchor", async ({ page }) => {
  await openInbox(page);
  const bar = page.getByRole("toolbar", { name: "Checked rows" });
  await page.getByRole("checkbox", { name: "Select “Review the Inbox”" }).check();
  await page.locator('.inbox-row[data-key="201"]').click({ modifiers: ["Shift"] });
  await expect(bar.getByText("3 selected")).toBeVisible();
  await page.getByRole("checkbox", { name: "Select “CI”" }).click({ modifiers: ["Shift"] });
  await expect(bar.getByText("4 selected")).toBeVisible();
  expect(await active(page)).toBe("alert:run_failed:RUN_1:1");
});

test("a bulk Mark read and Done send one call for every selected row", async ({ page }) => {
  await openInbox(page);
  await page.keyboard.press("Shift+J");
  await page.keyboard.press("Shift+J");
  const bar = page.getByRole("toolbar", { name: "Checked rows" });
  await bar.getByRole("button", { name: "Mark read" }).click();
  const sentKeys = async (cmd: string) => (await calls(page, cmd)).map((c) => (c.args as { key: string }).key);
  await expect.poll(() => sentKeys("mark_inbox_read")).toEqual(["202", "alert:check_failed:PR_7:abc:1", "201"]);
  await bar.getByRole("button", { name: "Done" }).click();
  await expect.poll(() => keys(page)).toEqual(["alert:run_failed:RUN_1:1"]);
  expect(await sentKeys("mark_inbox_done")).toEqual(["202", "alert:check_failed:PR_7:abc:1", "201"]);
  await expect(bar).toBeHidden();
});

test("Esc clears the selection before it leaves the Inbox", async ({ page }) => {
  await openInbox(page);
  await page.keyboard.press("Control+a");
  await expect(page.locator(".inbox-row.checked")).toHaveCount(4);
  await page.keyboard.press("Escape");
  await expect(page.locator(".inbox-row.checked")).toHaveCount(0);
  await expect(inbox(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(inbox(page)).toBeHidden();
});

test("the hint bar names the selection keys", async ({ page }) => {
  await openInbox(page);
  const hints = page.getByRole("contentinfo", { name: "Keyboard hints" });
  await expect(hints).toContainText("select all");
  await expect(hints).toContainText("select");
});

test("a refused done brings the row back and says why", async ({ page }) => {
  await openInbox(page);
  await answer(page, "mark_inbox_done", failure("GitHub refused the done"));
  await answer(page, "fetch", {
    ...EMPTY_SNAPSHOT,
    inbox: [{ ...ROWS[2], write: { state: "DoneRejected", reason: "Not Found" } }],
  });
  await page.keyboard.press("e");
  await expect(page.getByRole("status").filter({ hasText: "GitHub refused the done" })).toBeVisible();
  await expect.poll(() => keys(page)).toContain("202");
  await expect(page.locator('.inbox-row[data-key="202"] .inbox-note')).toHaveText("Not marked done: Not Found");
  expect((await calls(page, "fetch")).map((c) => c.args)).toContainEqual({ entity: "Inbox", ids: ["202"] });
});

test("a bulk Done where one of four writes is refused brings only that row back, with the reason", async ({ page }) => {
  await openInbox(page);
  await answer(page, "mark_inbox_done", byArg("key", { "202": failure("GitHub refused the done") }, true));
  await answer(page, "fetch", {
    ...EMPTY_SNAPSHOT,
    inbox: [{ ...ROWS[2], write: { state: "DoneRejected", reason: "Not Found" } }],
  });
  await page.keyboard.press("Control+a");
  await expect(page.locator(".inbox-row.checked")).toHaveCount(4);
  await page.keyboard.press("e");
  await expect(page.getByRole("status").filter({ hasText: "GitHub refused the done" })).toBeVisible();
  // The three that went through stay gone; the refused one is back, unchecked, with its note.
  await expect.poll(() => keys(page)).toEqual(["202"]);
  await expect(page.locator(".inbox-row.checked")).toHaveCount(0);
  await expect(page.locator('.inbox-row[data-key="202"] .inbox-note')).toHaveText("Not marked done: Not Found");
  expect(await calls(page, "mark_inbox_done")).toHaveLength(4);
  expect((await calls(page, "fetch")).map((c) => c.args)).toContainEqual({ entity: "Inbox", ids: ["202"] });
});

test("rows checked in one view are unchecked when the view changes to one that does not show them", async ({ page }) => {
  const muted = { ...ROWS[3], visibility: { kind: "Muted" } };
  await openInbox(page, [ROWS[0], ROWS[1], ROWS[2], muted]);
  const bar = page.getByRole("toolbar", { name: "Checked rows" });
  await page.keyboard.press("Control+a");
  await expect(bar.getByText("3 selected")).toBeVisible();
  await page.keyboard.press("Shift+H");
  const hidden = page.getByRole("listbox", { name: "Hidden Inbox items" });
  await expect(hidden.getByRole("option")).toHaveCount(1);
  await expect(bar).toBeHidden();
  // Back in the list, none of them is checked again.
  await page.keyboard.press("Shift+H");
  await expect(inbox(page).getByRole("option")).toHaveCount(3);
  await expect(page.locator(".inbox-row.checked")).toHaveCount(0);
  await expect(bar).toBeHidden();
});
