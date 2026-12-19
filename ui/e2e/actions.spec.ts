import { test, expect, type Locator, type Page } from "@playwright/test";
import { answer, byArg, calls, deferred, emit, EMPTY_SNAPSHOT, failure, issueView, mockIpc, settle, snap, tokenRgb } from "./tauri-mock.ts";
import { recordedExits, recordMotion, settled } from "./motion.ts";
import { expectOptions, pickOption } from "./select.ts";
import { expectHint } from "./tooltip.ts";

const REPO = "kuxyy/pard";

function workflow(id: string, name: string, dispatchable: boolean) {
  return {
    id,
    node_id: `W_${id}`,
    repo: REPO,
    name,
    path: `.github/workflows/${name.toLowerCase()}.yml`,
    state: "active",
    dispatchable,
    html_url: "",
    updated_at: "2026-12-12T00:00:00Z",
  };
}

function run(id: string, workflowId: string, workflowName: string, fields: Record<string, unknown> = {}) {
  return {
    id,
    node_id: `WFR_${id}`,
    repo: REPO,
    workflow_id: workflowId,
    workflow_name: workflowName,
    name: workflowName,
    run_number: Number(id),
    attempt: 1,
    status: "completed",
    conclusion: "success",
    head_sha: "abcdef1234567",
    head_branch: "main",
    event: "push",
    actor_login: "kuxyy",
    actor_avatar_url: "",
    html_url: "",
    created_at: `2026-12-12T10:0${id.slice(-1)}:00Z`,
    started_at: `2026-12-12T10:0${id.slice(-1)}:00Z`,
    updated_at: `2026-12-12T10:0${id.slice(-1)}:30Z`,
    completed_at: `2026-12-12T10:0${id.slice(-1)}:30Z`,
    last_transition_at: null,
    last_active_observed_at: null,
    ...fields,
  };
}

const CI = workflow("10", "CI", false);
const DEPLOY = workflow("20", "Deploy", true);
const CI_RUN = run("101", CI.id, CI.name);
const FAILED_RUN = run("102", CI.id, CI.name, { conclusion: "failure" });
const DEPLOY_RUN = run("103", DEPLOY.id, DEPLOY.name);

const PR = {
  node_id: "PR_38",
  repo: REPO,
  repo_id: "R_pard",
  number: 38,
  title: "App shell",
  author: { login: "kuxyy", avatar_url: "", is_bot: false },
  labels: [],
  state: "open",
  is_draft: false,
  head_oid: "fedcba7654321",
  head_ref_name: "kuxyy/app-shell",
  head_ref_id: "REF_38",
  head_repo: REPO,
  head_repo_id: "R_pard",
  base_ref_name: "main",
  is_head_default_branch: false,
  head_branch_deleted: false,
  default_merge_method: "Squash",
  review_decision: "review_required",
  requested_reviewers: [],
  check_rollup: "pending",
  merge_eligibility: "mergeable",
  group: null,
  closing_issue_ids: [],
  url: "",
  created_at: "2026-12-12T10:00:00Z",
  updated_at: "2026-12-12T11:00:00Z",
  merged_at: null,
  closed_at: null,
  body: "",
  write: null,
};

const SCHEMA = {
  phase: { state: "complete" },
  schema: {
    repo: REPO,
    workflow_id: DEPLOY.id,
    git_ref: "main",
    dispatchable: true,
    inputs: [
      { name: "target", description: "Where to deploy", required: true, default: null, input_type: "string", options: [] },
      { name: "env", description: null, required: true, default: "staging", input_type: "choice", options: ["staging", "prod"] },
    ],
  },
};

function step(number: number, name: string, conclusion: string | null, seconds: number) {
  return {
    number,
    name,
    status: conclusion === null ? "queued" : "completed",
    conclusion,
    started_at: conclusion === null ? null : "2026-12-12T10:02:00Z",
    completed_at: conclusion === null ? null : `2026-12-12T10:02:${String(seconds).padStart(2, "0")}Z`,
  };
}

function job(id: string, runId: string, name: string, conclusion: string, steps: unknown[]) {
  return {
    id,
    run_id: runId,
    run_attempt: 1,
    repo: REPO,
    name,
    status: "completed",
    conclusion,
    started_at: "2026-12-12T10:02:00Z",
    completed_at: "2026-12-12T10:02:40Z",
    html_url: "",
    steps,
  };
}

/** Two jobs: `lint` passed, `test` failed at "Run tests" (35 s) after a skipped step. */
function detail(runId: string, logTail: unknown = null, logJobId: string | null = null) {
  return {
    repo: REPO,
    run_id: runId,
    attempt: 1,
    run: null,
    jobs: [
      job("899", runId, "lint", "success", [step(1, "Set up job", "success", 1)]),
      job("900", runId, "test", "failure", [
        step(1, "Set up job", "success", 1),
        step(2, "Install the Tauri system libraries", "skipped", 0),
        step(3, "Run tests", "failure", 35),
      ]),
    ],
    jobs_read: { state: "complete" },
    log_job_id: logJobId,
    log_tail: logTail,
  };
}

async function start(
  page: Page,
  runs: unknown[] = [CI_RUN, FAILED_RUN, DEPLOY_RUN],
  runDetail: unknown = detail(FAILED_RUN.id),
  pullRequests: unknown[] = [],
) {
  await mockIpc(page, {
    app_info: { name: "pard", header: "less noise. more progress.", version: "0.1.0" },
    auth_state: true,
    sources: { repos: [REPO] },
    snapshot: {
      ...EMPTY_SNAPSHOT,
      issues: [issueView(1, "First issue")],
      pull_requests: pullRequests,
      actions_workflows: [CI, DEPLOY],
      actions_runs: runs,
    },
    fetch: EMPTY_SNAPSHOT,
    actions_request_run_detail: 1,
    actions_request_log_tail: 1,
    actions_request_dispatch_schema: 1,
    actions_run_detail: runDetail,
    actions_dispatch_schema: SCHEMA,
    actions_dispatch_workflow: "A_1",
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
  await page.keyboard.press("g");
  await page.keyboard.press("a");
  await expect(runList(page)).toBeFocused();
}

const runList = (page: Page) => page.getByRole("listbox", { name: "Runs" });
const filterButton = (page: Page) => page.getByRole("button", { name: /^Filter/ });
const filter = (page: Page, name: string) => page.getByRole("group", { name: "Filters" }).getByRole("combobox", { name });
/** Opens the Filter popover, which holds the five filters; it stays open while they are picked. */
async function openFilters(page: Page) {
  await filterButton(page).click();
  await expect(filter(page, "Workflow")).toBeFocused();
}

/** From the focused run list: `downs` rows down, then open it. */
async function openRun(page: Page, downs: number) {
  for (let i = 0; i < downs; i++) await page.keyboard.press("j");
  await page.keyboard.press("Enter");
  const pane = page.getByRole("region", { name: "Run detail" });
  await expect(pane).toBeFocused();
  return pane;
}

test("the run list reads like GitHub's: status, title, origin, branch, when and how long", async ({ page }) => {
  const prRun = run("104", CI.id, CI.name, {
    name: "feat(ui): app shell",
    event: "pull_request",
    head_branch: "kuxyy/app-shell",
    head_sha: PR.head_oid,
    status: "in_progress",
    conclusion: null,
    completed_at: null,
    created_at: "2026-12-12T10:09:00Z",
  });
  await start(page, [CI_RUN, FAILED_RUN, DEPLOY_RUN, prRun], detail(FAILED_RUN.id), [PR]);
  await expect(page.locator(".actions-count")).toHaveText("4 workflow runs");
  const rows = runList(page).getByRole("option");
  await expect(rows).toHaveCount(4);

  const active = page.locator("#run-104");
  // The in-progress icon spins (the CheckIcon animates while running).
  await expect(active.locator(".check-icon.running")).toBeVisible();
  await expect(active.locator(".actions-run-title")).toHaveText("feat(ui): app shell");
  await expect(active.locator(".actions-run-subtitle")).toHaveText("CI #104: Pull request #38 by kuxyy");
  await expect(active.locator(".actions-branch-pill .pill-text")).toHaveText("kuxyy/app-shell");
  await expect(active.locator(".actions-run-when")).toHaveText(/\d/);
  await expect(active.locator(".actions-run-duration")).toHaveText("In progress");

  const done = page.locator(`#run-${CI_RUN.id}`);
  await expect(done.locator(".check-icon.success")).toBeVisible();
  await expect(done.locator(".actions-run-subtitle")).toHaveText("CI #101: Commit abcdef1 pushed by kuxyy");
  await expect(done.locator(".actions-run-duration")).toHaveText("30s");
  await snap(page, "test-results/actions-list.png");
});

test("each filter menu narrows the runs, and a filter that matches nothing says so", async ({ page }) => {
  const prRun = run("104", CI.id, CI.name, { event: "pull_request", head_branch: "feat/x", actor_login: "ana", created_at: "2026-12-12T10:09:00Z" });
  await start(page, [CI_RUN, FAILED_RUN, DEPLOY_RUN, prRun]);
  const rows = runList(page).getByRole("option");
  await expect(rows).toHaveCount(4);
  const ids = async () => (await rows.evaluateAll((els) => els.map((e) => e.id)));

  await openFilters(page);
  await expectOptions(filter(page, "Workflow"), ["All workflows", "CI", "Deploy · manual"]);
  await pickOption(filter(page, "Workflow"), "Deploy · manual");
  expect(await ids()).toEqual(["run-103"]);
  await expect(page.locator(".actions-count")).toHaveText("1 workflow run");
  await pickOption(filter(page, "Workflow"), "All workflows");

  await expectOptions(filter(page, "Event"), ["All events", "pull_request", "push"]);
  await pickOption(filter(page, "Event"), "pull_request");
  expect(await ids()).toEqual(["run-104"]);
  await pickOption(filter(page, "Event"), "All events");

  await expectOptions(filter(page, "Status"), ["All statuses", "In progress", "Queued", "Success", "Failure", "Cancelled", "Skipped"]);
  await pickOption(filter(page, "Status"), "Failure");
  expect(await ids()).toEqual(["run-102"]);
  await pickOption(filter(page, "Status"), "All statuses");

  await pickOption(filter(page, "Branch"), "feat/x");
  expect(await ids()).toEqual(["run-104"]);
  await pickOption(filter(page, "Branch"), "All branches");

  await pickOption(filter(page, "Actor"), "kuxyy");
  expect(await ids()).toEqual(["run-103", "run-102", "run-101"]);
  await pickOption(filter(page, "Status"), "In progress");
  await expect(page.getByRole("region", { name: "No matching runs" })).toBeVisible();
});

test("an invalid dispatch input is corrected, then the request is accepted and the run shows running", async ({ page }) => {
  await start(page);
  await page.keyboard.press("d");
  const form = page.getByRole("form", { name: "Run Deploy" });
  await expect(form).toBeVisible();
  await expect(form.getByLabel("Branch or tag")).toBeFocused();
  await expect(form.getByLabel("target (required)")).toBeVisible();
  await expect(form.getByLabel("env (required)")).toHaveAttribute("data-value", "staging");

  // Required input missing: nothing is sent, the field says why and takes the focus.
  await form.getByRole("button", { name: "Run workflow" }).click();
  await expect(form.getByText("Required input 'target' is missing.")).toBeVisible();
  await expect(form.getByLabel("target (required)")).toBeFocused();
  expect(await calls(page, "actions_dispatch_workflow")).toHaveLength(0);

  await page.keyboard.type("web");
  await expect(form.getByText("Required input 'target' is missing.")).toHaveCount(0);
  await page.keyboard.press("Enter");
  await expect.poll(async () => (await calls(page, "actions_dispatch_workflow")).map((c) => c.args)).toEqual([
    { repo: REPO, workflowId: DEPLOY.id, gitRef: "main", inputs: { target: "web", env: "staging" } },
  ]);
  await expect(form).toHaveCount(0);
  await expect(runList(page)).toBeFocused();

  // Acceptance first, shown apart from any run.
  const command = { action_id: "A_1", repo: REPO, workflow_id: DEPLOY.id, run_id: null, attempt: null, kind: "dispatch", updated_at: 1 };
  await answer(page, "fetch", { ...EMPTY_SNAPSHOT, actions_commands: [{ ...command, state: "accepted", reason: null }] });
  await emit(page, "changed", { entity: "ActionsCommands", ids: ["A_1"] });
  await expect(page.getByRole("status", { name: "Command" })).toContainText("accepted by GitHub");

  // The next sync brings the run itself, running.
  const started = run("104", DEPLOY.id, DEPLOY.name, { status: "in_progress", conclusion: null, completed_at: null, created_at: "2026-12-12T10:09:00Z" });
  await answer(page, "fetch", { ...EMPTY_SNAPSHOT, actions_runs: [started] });
  await emit(page, "changed", { entity: "ActionsRuns", ids: [`${REPO}:104`] });
  await expect(page.locator("#run-104")).toContainText("In progress");
  await expect(page.locator("#run-104 .check-icon.running")).toBeVisible();
});

test("an opened run shows its jobs beside the failed job's steps, and a step's log tail opens under it", async ({ page }) => {
  await start(page);
  // Newest first: 103 Deploy, 102 failed CI, 101 CI.
  const pane = await openRun(page, 1);
  await expect.poll(async () => (await calls(page, "actions_request_run_detail")).map((c) => c.args)).toContainEqual({
    repo: REPO,
    runId: FAILED_RUN.id,
    attempt: 1,
  });
  await expect(runList(page)).toHaveCount(0);

  // Left: every job, the failed one chosen. Right: its steps.
  const jobs = pane.getByRole("list", { name: "Jobs" }).getByRole("button");
  await expect(jobs).toHaveCount(2);
  await expect(jobs.nth(0)).toContainText("lint");
  await expect(jobs.nth(1)).toHaveAttribute("aria-current", "true");
  await expect(jobs.nth(1).locator(".actions-duration")).toHaveText("40s");
  const steps = pane.getByRole("region", { name: "Job steps" });
  await expect(steps.locator(".actions-job-title")).toHaveText("CI/test");
  const card = steps.getByRole("list", { name: "Steps of test" });
  await expect(card.locator(".actions-step-name")).toHaveText(["Set up job", "Install the Tauri system libraries", "Run tests"]);
  await expect(card.locator(".actions-duration")).toHaveText(["1s", "0s", "35s"]);
  // The skipped step has nothing to open.
  await expect(card.getByRole("button")).toHaveCount(2);
  // The run view sits on the page card: no box of its own between the card and the steps.
  const boxes = await card.evaluate((list) => {
    const found: string[] = [];
    for (let el: Element | null = list; el && !el.matches(".app-main"); el = el.parentElement) {
      const style = getComputedStyle(el);
      if (style.backgroundColor !== "rgba(0, 0, 0, 0)" || style.borderTopWidth !== "0px") found.push(el.className);
    }
    return found;
  });
  expect(boxes).toEqual([]);
  await expect(pane.getByRole("button", { name: "Re-run failed jobs" })).toBeEnabled();
  await expect(pane.getByRole("button", { name: "Cancel run" })).toBeDisabled();

  // J and K move between jobs.
  await page.keyboard.press("k");
  await expect(jobs.nth(0)).toHaveAttribute("aria-current", "true");
  await expect(steps.locator(".actions-job-title")).toHaveText("CI/lint");
  await page.keyboard.press("j");
  await expect(steps.locator(".actions-job-title")).toHaveText("CI/test");

  const failed = card.getByRole("button", { name: /Run tests/ });
  await failed.focus();
  await answer(page, "actions_run_detail", detail(FAILED_RUN.id, { state: "unavailable", reason: "expired", message: "The log link expired." }, "900"));
  await page.keyboard.press("Enter");
  await expect(failed).toHaveAttribute("aria-expanded", "true");
  await expect.poll(async () => (await calls(page, "actions_request_log_tail")).map((c) => c.args)).toEqual([
    { repo: REPO, runId: FAILED_RUN.id, attempt: 1, jobId: "900", byteLimit: null },
  ]);
  const tail = card.getByRole("region", { name: "Log tail" });
  await expect(tail).toContainText("Log tail unavailable");
  await expect(tail).toContainText("The log link expired.");
  const retry = tail.getByRole("button", { name: "Retry" });
  await expect(retry).toBeVisible();

  await answer(page, "actions_run_detail", detail(FAILED_RUN.id, { state: "empty" }, "900"));
  await retry.click();
  await expect(tail).toContainText("Log is empty (0 bytes)");
  await expect(tail.getByRole("button", { name: "Retry" })).toHaveCount(0);

  await answer(page, "actions_run_detail", detail(FAILED_RUN.id, {
    state: "ready",
    text: "error: assertion failed",
    scope: { kind: "failed_step", step_name: "Run tests" },
    byte_start: 43717,
    byte_end: 45764,
    total_bytes: 45765,
    truncated: true,
  }, "900"));
  await emit(page, "sync-status", { rest_requests: 2, graphql_points: 0, failures: [] });
  await expect(tail).toContainText("Failed step: Run tests");
  await snap(page, "test-results/actions-two-panes.png");
  await expect(tail).toContainText("error: assertion failed");

  // Closing the step hides its tail; opening it again asks for nothing more.
  await failed.click();
  await expect(tail).toHaveCount(0);
  await failed.click();
  await expect(card.getByRole("region", { name: "Log tail" })).toContainText("error: assertion failed");
  expect(await calls(page, "actions_request_log_tail")).toHaveLength(2);
});

test("a failed job without a failed step offers its own tail", async ({ page }) => {
  const broken = {
    ...detail(FAILED_RUN.id),
    jobs: [job("901", FAILED_RUN.id, "setup", "failure", [step(1, "Set up job", "success", 1)])],
  };
  await start(page, undefined, broken);
  const pane = await openRun(page, 1);
  await pane.getByRole("button", { name: "Show job tail" }).click();
  await expect.poll(async () => (await calls(page, "actions_request_log_tail")).map((c) => c.args)).toEqual([
    { repo: REPO, runId: FAILED_RUN.id, attempt: 1, jobId: "901", byteLimit: null },
  ]);
  await expect(pane.getByRole("region", { name: "Log tail" })).toBeVisible();
});

test("the close button and Esc both go back to the runs, on the run that was open", async ({ page }) => {
  await start(page);
  let pane = await openRun(page, 1);
  await pane.getByRole("button", { name: "Close run" }).click();
  await expect(pane).toHaveCount(0);
  await expect(runList(page)).toBeFocused();
  await expect(page.locator(`#run-${FAILED_RUN.id}`)).toHaveAttribute("aria-selected", "true");

  pane = await openRun(page, 0);
  await page.keyboard.press("Escape");
  await expect(pane).toHaveCount(0);
  await expect(runList(page)).toBeFocused();

  pane = await openRun(page, 0);
  await pane.getByRole("button", { name: "Back", exact: true }).click();
  await expect(runList(page)).toBeFocused();
});

test("a narrow window never scrolls sideways, in the list or in an opened run", async ({ page }) => {
  await page.setViewportSize({ width: 760, height: 800 });
  const long = run("104", CI.id, CI.name, {
    head_branch: "feature/a-really-long-branch-name-from-an-agent-session",
    created_at: "2026-12-12T10:09:00Z",
  });
  await start(page, [CI_RUN, FAILED_RUN, DEPLOY_RUN, long]);
  const overflow = () => page.locator(".actions-screen").evaluate((el) => el.scrollWidth - el.clientWidth);
  expect(await overflow()).toBeLessThanOrEqual(0);
  // The long branch shrinks with an ellipsis inside its column; the menu stays inside the list.
  const list = await runList(page).boundingBox();
  const cell = await page.locator("#run-104 .actions-run-branch").boundingBox();
  const pill = await page.locator("#run-104 .actions-branch-pill .pill-text").boundingBox();
  const menu = await page.locator("#run-104 .actions-icon-button").boundingBox();
  if (list === null || cell === null || pill === null || menu === null) throw new Error("missing box");
  expect(pill.x + pill.width).toBeLessThanOrEqual(cell.x + cell.width + 0.5);
  expect(menu.x + menu.width).toBeLessThanOrEqual(list.x + list.width + 0.5);
  await expectHint(page, page.locator("#run-104 .actions-branch-pill .pill-text"), long.head_branch);

  await openRun(page, 0);
  expect(await overflow()).toBeLessThanOrEqual(0);
});

test("shortcut hints are key chips, in the footer and the buttons' tooltips, and a dispatch input is described by its note and error", async ({ page }) => {
  await start(page);
  await expect(page.locator(".hint-bar kbd.key")).toHaveText(["J", "K", "X", "Enter", "D", "Esc"]);
  await expect(page.locator(".actions-toolbar kbd")).toHaveCount(0);
  await expectHint(page, page.getByRole("button", { name: "Run workflow" }), "Run workflowD");
  await page.getByRole("button", { name: "Run workflow" }).click();
  const form = page.getByRole("form", { name: "Run Deploy" });
  await expectHint(page, form.getByRole("button", { name: "Run workflow" }), "Run workflowEnter");
  await expectHint(page, form.getByRole("button", { name: "Cancel" }), "CancelEsc");
  const target = form.getByLabel("target (required)");
  await expect(target).toHaveAccessibleDescription("Where to deploy");
  await form.getByRole("button", { name: /Run workflow/ }).click();
  await expect(target).toHaveAccessibleDescription("Where to deploy Required input 'target' is missing.");
  await form.getByRole("button", { name: "Cancel" }).click();

  await runList(page).focus();
  await openRun(page, 0);
  await expect(page.locator(".hint-bar kbd.key")).toHaveText(["J", "K", "Esc"]);
  await expectHint(page, page.getByRole("button", { name: "Close run" }), "Close runEsc");
});

test("with many runs the active one scrolls into view", async ({ page }) => {
  await page.setViewportSize({ width: 760, height: 600 });
  const many = Array.from({ length: 20 }, (_, i) => run(String(200 + i), CI.id, CI.name, {
    created_at: `2026-12-12T10:${String(10 + i).padStart(2, "0")}:00Z`,
  }));
  await start(page, many);
  const inside = async () => {
    const area = await page.locator(".actions-runs").boundingBox();
    const box = await page.locator(".actions-run-row.selected").boundingBox();
    if (area === null || box === null) return false;
    return box.y >= area.y - 0.5 && box.y + box.height <= area.y + area.height + 0.5;
  };
  for (let i = 0; i < 15; i++) await page.keyboard.press("j");
  await expect(page.locator(".actions-run-row.selected")).toHaveId("run-204");
  await expect.poll(inside).toBe(true);
});

test("a failed run is re-run, failed jobs or all, from its pane or its row menu, and acceptance shows apart from the run", async ({ page }) => {
  await start(page);
  // Newest first: 103 Deploy, 102 failed CI, 101 CI.
  const pane = await openRun(page, 1);
  await pane.getByRole("button", { name: "Re-run failed jobs" }).click();
  await pane.getByRole("button", { name: "Re-run all jobs" }).click();
  await expect.poll(async () => (await calls(page, "actions_rerun_workflow_run")).map((c) => c.args)).toEqual([
    { repo: REPO, runId: FAILED_RUN.id, observedAttempt: 1, failedOnly: true },
    { repo: REPO, runId: FAILED_RUN.id, observedAttempt: 1, failedOnly: false },
  ]);
  expect(await calls(page, "actions_cancel_workflow_run")).toHaveLength(0);

  const accepted = {
    action_id: "A_2", repo: REPO, workflow_id: null, run_id: FAILED_RUN.id, attempt: 1,
    kind: "rerun_failed_jobs", state: "accepted", reason: null, updated_at: 2,
  };
  await answer(page, "fetch", { ...EMPTY_SNAPSHOT, actions_commands: [accepted] });
  await emit(page, "changed", { entity: "ActionsCommands", ids: ["A_2"] });
  await expect(pane.getByRole("status", { name: "Command" })).toContainText("Re-run of failed jobs accepted by GitHub");

  // Back on the list, the row still reads failed: accepting the command does not restart it.
  await page.keyboard.press("Escape");
  const row = page.locator(`#run-${FAILED_RUN.id}`);
  await expect(row.locator(".check-icon.failure")).toBeVisible();

  // The row's menu re-runs without opening the run, and offers no cancel for a finished one.
  await row.getByRole("button", { name: "Actions for run CI #102" }).click();
  const menu = page.getByRole("menu", { name: "Actions for run CI #102" });
  await expect(menu.getByRole("menuitem")).toHaveText(["Re-run all jobs", "Re-run failed jobs"]);
  await menu.getByRole("menuitem", { name: "Re-run failed jobs" }).click();
  await expect(menu).toHaveCount(0);
  await expect(page.getByRole("region", { name: "Run detail" })).toHaveCount(0);
  await expect.poll(async () => (await calls(page, "actions_rerun_workflow_run")).length).toBe(3);
  expect((await calls(page, "actions_rerun_workflow_run"))[2]?.args).toEqual(
    { repo: REPO, runId: FAILED_RUN.id, observedAttempt: 1, failedOnly: true },
  );
});

test("a running run is cancelled; a refused cancel says why; an older attempt has no controls", async ({ page }) => {
  const running = run("105", CI.id, CI.name, {
    status: "in_progress", conclusion: null, completed_at: null, attempt: 2, created_at: "2026-12-12T10:09:00Z",
  });
  await start(page, [running], { ...detail(running.id), attempt: 2, jobs: [] });

  // Its row menu only cancels, by keyboard.
  const menuButton = page.locator("#run-105").getByRole("button", { name: "Actions for run CI #105" });
  await menuButton.focus();
  await page.keyboard.press("Enter");
  const menu = page.getByRole("menu", { name: "Actions for run CI #105" });
  await expect(menu.getByRole("menuitem")).toHaveText(["Cancel run"]);
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);
  await expect(menuButton).toBeFocused();
  expect(await calls(page, "actions_cancel_workflow_run")).toHaveLength(0);

  await runList(page).focus();
  const pane = await openRun(page, 0);
  await expect(pane.getByRole("button", { name: "Re-run all jobs" })).toBeDisabled();
  await expect(pane.getByRole("button", { name: "Re-run failed jobs" })).toBeDisabled();

  await answer(page, "actions_cancel_workflow_run", failure("The run already finished"));
  await pane.getByRole("button", { name: "Cancel run" }).click();
  await expect.poll(async () => (await calls(page, "actions_cancel_workflow_run")).map((c) => c.args)).toEqual([
    { repo: REPO, runId: running.id, observedAttempt: 2 },
  ]);
  await expect(pane.getByRole("alert").filter({ hasText: "The run already finished" })).toBeVisible();

  await pickOption(pane.getByRole("combobox", { name: "Attempt" }), "1");
  for (const name of ["Re-run all jobs", "Re-run failed jobs", "Cancel run"]) {
    await expect(pane.getByRole("button", { name })).toBeDisabled();
  }
});

test("a row menu leaves with the surface motion, and a branch is a neutral outlined pill", async ({ page }) => {
  await start(page);
  const pill = page.locator(".actions-branch-pill").first();
  await expect(pill).toHaveCSS("height", "24px");
  await expect(pill).toHaveCSS("border-top-color", await tokenRgb(page, "--border-default"));
  await runList(page).getByRole("button", { name: /^Actions for run/ }).first().click();
  const menu = page.getByRole("menu");
  await expect(menu).toBeVisible();
  await settled(menu);
  await recordMotion(page, ".actions-menu");
  await page.keyboard.press("Escape");
  await expect.poll(() => recordedExits(page)).toEqual(["closed opacity to 0", "closed scale to 0.98"]);
  await expect(menu).toHaveCount(0);
});

test("a run with no job says so in the middle of the area below the job bar", async ({ page }) => {
  await start(page, [FAILED_RUN], { ...detail(FAILED_RUN.id), jobs: [] });
  const pane = await openRun(page, 0);
  const empty = pane.getByRole("region", { name: "No jobs" });
  const bar = await pane.locator(".actions-job-bar").boundingBox();
  const area = await pane.getByRole("region", { name: "Job steps" }).boundingBox();
  const drawing = await empty.locator(".empty-drawing").boundingBox();
  const text = await empty.locator(".empty-text").boundingBox();
  if (bar === null || area === null || drawing === null || text === null) throw new Error("no box");
  // The area below the bar ends with the pane, spans the bar's width and starts 12 px under the bar.
  const top = bar.y + bar.height + 12;
  const bottom = area.y + area.height;
  expect(Math.abs((drawing.y + text.y + text.height) / 2 - (top + bottom) / 2)).toBeLessThanOrEqual(2);
  expect(Math.abs(drawing.x + drawing.width / 2 - (bar.x + bar.width / 2))).toBeLessThanOrEqual(2);
  await snap(page, "test-results/actions-no-jobs.png");
});

test("the toolbar stays on one line at 950 px, its five filters behind one Filter button that counts them and keeps them on the keyboard", async ({ page }) => {
  await page.setViewportSize({ width: 950, height: 1042 });
  const prRun = run("104", CI.id, CI.name, { event: "pull_request", head_branch: "feat/x", actor_login: "ana", created_at: "2026-12-12T10:09:00Z" });
  await start(page, [CI_RUN, FAILED_RUN, DEPLOY_RUN, prRun]);

  // One line: everything in the bar is level, and the filters are not drawn until asked for.
  const middles = await page.locator(".actions-toolbar").locator("> *, > * > *").evaluateAll((els) =>
    els
      .filter((e) => e.getBoundingClientRect().height > 0)
      .map((e) => Math.round(e.getBoundingClientRect().top + e.getBoundingClientRect().height / 2)),
  );
  expect(new Set(middles).size).toBe(1);
  const bar = await page.locator(".actions-toolbar").boundingBox();
  expect(bar?.height).toBeLessThan(60);
  await expect(page.getByRole("group", { name: "Filters" })).toHaveCount(0);
  await expect(filterButton(page)).toHaveText("Filter");

  // The keyboard opens it on the first filter, Tab walks the others, Esc gives the focus back.
  await filterButton(page).focus();
  await page.keyboard.press("Enter");
  await expect(filter(page, "Workflow")).toBeFocused();
  for (const name of ["Event", "Status", "Branch", "Actor"]) {
    await page.keyboard.press("Tab");
    await expect(filter(page, name)).toBeFocused();
  }
  await page.keyboard.press("Escape");
  await expect(page.getByRole("group", { name: "Filters" })).toHaveCount(0);
  await expect(filterButton(page)).toBeFocused();

  // The button counts the filters that are on.
  await filterButton(page).click();
  await pickOption(filter(page, "Event"), "pull_request");
  await pickOption(filter(page, "Actor"), "ana");
  await expect(filterButton(page)).toHaveText("Filter2");
  await expect(filterButton(page)).toHaveAccessibleName("Filter, 2 on");
  await snap(page, "test-results/actions-filter-menu.png");
  await page.getByRole("button", { name: "Clear filters" }).click();
  await expect(filterButton(page)).toHaveText("Filter");
  await expect(runList(page).getByRole("option")).toHaveCount(4);

  // A press outside closes it.
  await page.locator(".actions-count").click();
  await expect(page.getByRole("group", { name: "Filters" })).toHaveCount(0);
});

test("a run's subtitle that is cut shows in full on a tooltip, and a whole one has none", async ({ page }) => {
  await page.setViewportSize({ width: 950, height: 1042 });
  const long = run("104", CI.id, "Build and publish the release artifacts for every supported platform and architecture", {
    created_at: "2026-12-12T10:09:00Z",
    actor_login: "an-agent-with-a-very-long-session-name",
  });
  await start(page, [CI_RUN, long]);
  const cut = page.locator("#run-104 .actions-run-subtitle");
  expect(await cut.evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(true);
  await expectHint(
    page,
    cut,
    "Build and publish the release artifacts for every supported platform and architecture #104: Commit abcdef1 pushed by an-agent-with-a-very-long-session-name",
  );
  const whole = page.locator(`#run-${CI_RUN.id} .actions-run-subtitle`);
  await page.mouse.move(0, 0);
  await whole.hover();
  // Waits out the tooltip's delay: one that shows is the failure, so not showing is what times out.
  await expect(page.getByRole("tooltip"))
    .toBeVisible({ timeout: 1500 })
    .then(
      () => {
        throw new Error("a subtitle that is not cut showed a tooltip");
      },
      () => undefined,
    );
  await snap(page, "test-results/actions-subtitle-tooltip.png");
});

test("runs are selected like issues, by key, checkbox and Shift click, and the bulk commands skip the runs they do not fit", async ({ page }) => {
  await page.setViewportSize({ width: 950, height: 1042 });
  const running = run("104", CI.id, CI.name, { status: "in_progress", conclusion: null, completed_at: null });
  const failedToo = run("105", DEPLOY.id, DEPLOY.name, { conclusion: "failure" });
  await start(page, [CI_RUN, FAILED_RUN, DEPLOY_RUN, running, failedToo]);
  await answer(page, "actions_rerun_workflow_run", "ok");
  await answer(page, "actions_cancel_workflow_run", "ok");
  // Newest first: 105 failed, 104 running, 103 ok, 102 failed, 101 ok.
  const rows = runList(page).getByRole("option");
  await expect(rows).toHaveCount(5);
  const pill = page.getByRole("toolbar", { name: "Bulk actions" });
  const checked = () => rows.evaluateAll((els) => els.filter((e) => e.getAttribute("data-checked") === "true").map((e) => e.id));
  await expect(pill).toHaveCount(0);

  // Shift+J and Shift+K extend and shrink a range from the active run.
  await page.keyboard.press("Shift+J");
  await page.keyboard.press("Shift+ArrowDown");
  await expect(pill).toContainText("3 selected");
  expect(await checked()).toEqual(["run-105", "run-104", "run-103"]);
  await page.keyboard.press("Shift+K");
  expect(await checked()).toEqual(["run-105", "run-104"]);
  await expect(rows.nth(0)).toHaveAttribute("aria-selected", "true");
  await expect(rows.nth(2)).toHaveAttribute("aria-selected", "false");
  await expect(rows.nth(0).locator(".row-check")).toHaveCSS("opacity", "1");
  await expect(rows.nth(4).locator(".row-check")).toHaveCSS("opacity", "1");
  await settled(rows.nth(1));
  await snap(page, "test-results/actions-bulk.png");

  // Esc clears the selection first, and stays on the list.
  await page.keyboard.press("Escape");
  await expect(pill).toHaveCount(0);
  await expect(runList(page)).toBeFocused();

  // X checks the active run (104, where the range left it), a checkbox another, Shift click a range from the anchor.
  await page.keyboard.press("x");
  await page.locator("#run-102 .row-check").click();
  expect(await checked()).toEqual(["run-104", "run-102"]);
  await page.locator("#run-101").click({ modifiers: ["Shift"] });
  expect(await checked()).toEqual(["run-104", "run-102", "run-101"]);
  await expect(page.getByRole("region", { name: "Run detail" })).toHaveCount(0);
  await pill.getByRole("button", { name: "Clear" }).click();
  await expect(pill).toHaveCount(0);

  // Select all, then re-run failed jobs: only the two failed runs are sent, the rest are skipped and counted.
  await runList(page).focus();
  await page.keyboard.press("ControlOrMeta+a");
  await expect(pill).toContainText("5 selected");
  await expect(pill.getByRole("button", { name: "Select all" })).toHaveCount(0);
  await pill.getByRole("button", { name: "Re-run failed jobs" }).click();
  await expect.poll(async () => (await calls(page, "actions_rerun_workflow_run")).map((c) => c.args)).toEqual([
    { repo: REPO, runId: "105", observedAttempt: 1, failedOnly: true },
    { repo: REPO, runId: "102", observedAttempt: 1, failedOnly: true },
  ]);
  const note = page.locator(".actions-bulk-note");
  await expect(note).toHaveText("Re-ran failed jobs of 2 runs. Skipped 3 runs: no failed jobs.");
  await expect(pill).toHaveCount(0);
  expect(await calls(page, "actions_cancel_workflow_run")).toHaveLength(0);

  // Cancel, by key: only the running one is sent.
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.press("c");
  await expect.poll(async () => (await calls(page, "actions_cancel_workflow_run")).map((c) => c.args)).toEqual([
    { repo: REPO, runId: "104", observedAttempt: 1 },
  ]);
  await expect(note).toHaveText("Cancelled 1 run. Skipped 4 runs: not in progress.");
  expect(await calls(page, "actions_rerun_workflow_run")).toHaveLength(2);

  // Nothing fits: nothing is sent, and it says so.
  await page.locator("#run-101 .row-check").click();
  await pill.getByRole("button", { name: "Cancel run" }).click();
  await expect(note).toHaveText("No selected run is in progress.");
  expect(await calls(page, "actions_cancel_workflow_run")).toHaveLength(1);
});

/** Five runs in progress, 101 to 103 on `main` and 104, 105 on `dev`, newest first. */
const RUNNING = ["101", "102", "103", "104", "105"].map((id) =>
  run(id, CI.id, CI.name, {
    status: "in_progress",
    conclusion: null,
    completed_at: null,
    head_branch: Number(id) <= 103 ? "main" : "dev",
  }),
);

async function boxOf(locator: Locator) {
  const box = await locator.boundingBox();
  if (box === null) throw new Error("not on screen");
  return box;
}

const checkedRuns = (page: Page) =>
  runList(page)
    .getByRole("option")
    .evaluateAll((els) => els.filter((e) => e.getAttribute("data-checked") === "true").map((e) => e.id));

test("a bulk command that partly fails says how many went through and why the rest did not, and keeps those runs selected", async ({ page }) => {
  await start(page, RUNNING);
  await answer(page, "actions_cancel_workflow_run", byArg("runId", { "103": failure("The run already finished") }, "ok"));
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.press("c");
  const note = page.locator(".actions-bulk-note");
  await expect(note).toHaveText("Cancelled 4 of 5 runs. 1 failed: The run already finished.");
  expect(await calls(page, "actions_cancel_workflow_run")).toHaveLength(5);
  // Only the run that failed is still checked, so it can be tried again.
  await expect(page.getByRole("toolbar", { name: "Bulk actions" })).toContainText("1 selected");
  expect(await checkedRuns(page)).toEqual(["run-103"]);
  await expect(page.locator(".problem, [role=alert]").filter({ hasText: "already finished" })).toHaveCount(0);
});

test("a bulk command in flight waits: a second key press or button click sends nothing more", async ({ page }) => {
  await start(page, RUNNING);
  await answer(page, "actions_cancel_workflow_run", deferred("cancel"));
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.press("c");
  await expect.poll(async () => (await calls(page, "actions_cancel_workflow_run")).length).toBe(5);
  const pill = page.getByRole("toolbar", { name: "Bulk actions" });
  for (const name of ["Re-run failed jobs", "Cancel run", "Clear"]) {
    await expect(pill.getByRole("button", { name })).toBeDisabled();
  }
  await page.keyboard.press("c");
  await page.keyboard.press("r");
  await expect(pill).toContainText("5 selected");
  expect(await calls(page, "actions_cancel_workflow_run")).toHaveLength(5);
  expect(await calls(page, "actions_rerun_workflow_run")).toHaveLength(0);
  await settle(page, "cancel", "ok");
  await expect(page.locator(".actions-bulk-note")).toHaveText("Cancelled 5 runs.");
  await expect(pill).toHaveCount(0);
  expect(await calls(page, "actions_cancel_workflow_run")).toHaveLength(5);
});

test("checked runs that a filter hides are unchecked: the count and the bulk command see only the rows shown", async ({ page }) => {
  await start(page, RUNNING);
  await answer(page, "actions_cancel_workflow_run", "ok");
  const pill = page.getByRole("toolbar", { name: "Bulk actions" });
  await page.keyboard.press("ControlOrMeta+a");
  await expect(pill).toContainText("5 selected");
  await openFilters(page);
  await pickOption(filter(page, "Branch"), "main");
  await page.keyboard.press("Escape");
  await expect(runList(page).getByRole("option")).toHaveCount(3);
  await expect(pill).toContainText("3 selected");
  // The hidden ones do not come back with the filter lifted.
  await filterButton(page).click();
  await page.getByRole("button", { name: "Clear filters" }).click();
  await page.keyboard.press("Escape");
  await expect(runList(page).getByRole("option")).toHaveCount(5);
  await expect(pill).toContainText("3 selected");
  expect(await checkedRuns(page)).toEqual(["run-103", "run-102", "run-101"]);
  await runList(page).focus();
  await page.keyboard.press("c");
  await expect.poll(async () => (await calls(page, "actions_cancel_workflow_run")).map((c) => (c.args as { runId: string }).runId).sort()).toEqual(["101", "102", "103"]);
});

test("a Shift click on a run keeps the keys with the run list", async ({ page }) => {
  await start(page, RUNNING);
  await answer(page, "actions_cancel_workflow_run", "ok");
  // The focus is elsewhere (the Filter button), then a Shift click on a row and on a checkbox.
  await filterButton(page).focus();
  await page.locator("#run-103").click({ modifiers: ["Shift"] });
  await expect(runList(page)).toBeFocused();
  await filterButton(page).focus();
  await page.locator("#run-101 .row-check").click({ modifiers: ["Shift"] });
  await expect(runList(page)).toBeFocused();
  await page.keyboard.press("c");
  await expect.poll(async () => (await calls(page, "actions_cancel_workflow_run")).length).toBeGreaterThan(0);
});

test("the filter panel opens above its button when the window has no room below, and stays inside the window", async ({ page }) => {
  await start(page, RUNNING);
  const panel = page.getByRole("group", { name: "Filters" });
  // Room below: it opens under the button, as before.
  await filterButton(page).click();
  const button = await boxOf(filterButton(page));
  await settled(panel);
  const below = await boxOf(panel);
  expect(below.y).toBeGreaterThanOrEqual(button.y + button.height);
  await page.keyboard.press("Escape");
  await expect(panel).toHaveCount(0);

  // No room below: it moves up, whole inside the window.
  await page.setViewportSize({ width: 950, height: 380 });
  await filterButton(page).click();
  await settled(panel);
  const box = await boxOf(panel);
  const edge = await boxOf(filterButton(page));
  expect(box.y).toBeLessThan(edge.y + edge.height);
  expect(box.y + box.height).toBeLessThanOrEqual(380);
  expect(box.x + box.width).toBeLessThanOrEqual(950);
});
