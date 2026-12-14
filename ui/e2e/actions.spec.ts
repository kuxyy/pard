import { test, expect, type Page } from "@playwright/test";
import { answer, calls, emit, EMPTY_SNAPSHOT, failure, issueView, mockIpc } from "./tauri-mock.ts";
import { pickOption } from "./select.ts";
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

function detail(runId: string, logTail: unknown = null, logJobId: string | null = null) {
  return {
    repo: REPO,
    run_id: runId,
    attempt: 1,
    run: null,
    jobs: [
      {
        id: "900",
        run_id: runId,
        run_attempt: 1,
        repo: REPO,
        name: "test",
        status: "completed",
        conclusion: "failure",
        started_at: null,
        completed_at: null,
        html_url: "",
        steps: [
          { number: 1, name: "Checkout", status: "completed", conclusion: "success", started_at: null, completed_at: null },
          { number: 2, name: "Run tests", status: "completed", conclusion: "failure", started_at: null, completed_at: null },
        ],
      },
    ],
    jobs_read: { state: "complete" },
    log_job_id: logJobId,
    log_tail: logTail,
  };
}

async function start(page: Page, runs: unknown[] = [CI_RUN, FAILED_RUN, DEPLOY_RUN], runDetail: unknown = detail(FAILED_RUN.id)) {
  await mockIpc(page, {
    app_info: { name: "pard", header: "less noise. more progress.", version: "0.1.0" },
    auth_state: true,
    sources: { repos: [REPO], projects: [] },
    snapshot: {
      ...EMPTY_SNAPSHOT,
      issues: [issueView(1, "First issue")],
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
  await expect(page.getByRole("listbox", { name: "Workflows" })).toBeFocused();
}

test("a workflow is chosen by keyboard and filters the runs", async ({ page }) => {
  await start(page);
  const runs = page.getByRole("listbox", { name: "Runs" }).getByRole("option");
  await expect(runs).toHaveCount(3);
  // All workflows, CI, Deploy: two steps down is Deploy.
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("j");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("listbox", { name: "Runs" })).toBeFocused();
  await expect(runs).toHaveCount(1);
  await expect(runs.first()).toContainText("Deploy");
  await expect(page.getByRole("option", { name: /Deploy/, selected: true })).toBeVisible();
});

test("an invalid dispatch input is corrected, then the request is accepted and the run shows running", async ({ page }) => {
  await start(page);
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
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

  // Acceptance first, shown apart from any run.
  const command = { action_id: "A_1", repo: REPO, workflow_id: DEPLOY.id, run_id: null, attempt: null, kind: "dispatch", updated_at: 1 };
  await answer(page, "fetch", { ...EMPTY_SNAPSHOT, actions_commands: [{ ...command, state: "accepted", reason: null }] });
  await emit(page, "changed", { entity: "ActionsCommands", ids: ["A_1"] });
  await expect(page.getByRole("status", { name: "Command" })).toContainText("accepted by GitHub");

  // The next sync brings the run itself, running.
  const started = run("104", DEPLOY.id, DEPLOY.name, { status: "in_progress", conclusion: null, completed_at: null, created_at: "2026-12-12T10:09:00Z" });
  await answer(page, "fetch", { ...EMPTY_SNAPSHOT, actions_runs: [started] });
  await emit(page, "changed", { entity: "ActionsRuns", ids: [`${REPO}:104`] });
  await expect(page.locator("#run-104")).toContainText("in progress");
});

test("a failed step's log tail tells a missing tail from an empty one", async ({ page }) => {
  await start(page);
  await page.keyboard.press("Enter");
  // Newest first: 103 Deploy, 102 failed CI, 101 CI.
  await page.keyboard.press("j");
  await page.keyboard.press("Enter");
  const detailPane = page.getByRole("region", { name: "Run detail" });
  await expect(detailPane).toBeFocused();
  await expect.poll(async () => (await calls(page, "actions_request_run_detail")).map((c) => c.args)).toContainEqual({
    repo: REPO,
    runId: FAILED_RUN.id,
    attempt: 1,
  });
  await expect(detailPane.getByRole("button", { name: "Re-run failed jobs" })).toBeEnabled();
  await expect(detailPane.getByRole("button", { name: "Cancel run" })).toBeDisabled();

  const showLog = detailPane.getByRole("button", { name: "Show log" });
  await showLog.focus();
  await answer(page, "actions_run_detail", detail(FAILED_RUN.id, { state: "unavailable", reason: "expired", message: "The log link expired." }, "900"));
  await page.keyboard.press("Enter");
  await expect.poll(async () => (await calls(page, "actions_request_log_tail")).map((c) => c.args)).toEqual([
    { repo: REPO, runId: FAILED_RUN.id, attempt: 1, jobId: "900", byteLimit: null },
  ]);
  const tail = detailPane.getByRole("region", { name: "Log tail" });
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
  await expect(tail).toContainText("error: assertion failed");
});

test("the empty run detail stays inside its pane and a narrow window never scrolls sideways", async ({ page }) => {
  await page.setViewportSize({ width: 760, height: 800 });
  await start(page);
  const pane = await page.getByRole("region", { name: "Run detail" }).boundingBox();
  const empty = await page.getByRole("region", { name: "No run open" }).boundingBox();
  expect(pane).not.toBeNull();
  expect(empty).not.toBeNull();
  if (pane === null || empty === null) return;
  expect(empty.x).toBeGreaterThanOrEqual(pane.x);
  expect(empty.y).toBeGreaterThanOrEqual(pane.y);
  expect(empty.x + empty.width).toBeLessThanOrEqual(pane.x + pane.width + 0.5);
  expect(empty.y + empty.height).toBeLessThanOrEqual(pane.y + pane.height + 0.5);
  const overflow = await page.locator(".actions-screen").evaluate((el) => el.scrollWidth - el.clientWidth);
  expect(overflow).toBeLessThanOrEqual(0);
  // Rows keep their status badge inside the list.
  const list = await page.getByRole("listbox", { name: "Runs" }).boundingBox();
  const badge = await page.locator("#run-102 .actions-badge").boundingBox();
  if (list === null || badge === null) throw new Error("missing box");
  expect(badge.x + badge.width).toBeLessThanOrEqual(list.x + list.width + 0.5);
});

test("shortcut hints are key chips, in the footer and the buttons' tooltips, and a dispatch input is described by its note and error", async ({ page }) => {
  await start(page);
  const header = page.locator(".actions-header");
  await expect(page.locator(".hint-bar kbd.key")).toHaveText(["J", "K", "Enter", "Esc"]);
  await expect(header.locator("kbd")).toHaveCount(0);
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await expectHint(page, page.getByRole("button", { name: "Run workflow" }), "Run workflowD");
  await page.keyboard.press("d");
  const form = page.getByRole("form", { name: "Run Deploy" });
  await expectHint(page, form.getByRole("button", { name: "Run workflow" }), "Run workflowEnter");
  await expectHint(page, form.getByRole("button", { name: "Cancel" }), "CancelEsc");
  const target = form.getByLabel("target (required)");
  await expect(target).toHaveAccessibleDescription("Where to deploy");
  await form.getByRole("button", { name: /Run workflow/ }).click();
  await expect(target).toHaveAccessibleDescription("Where to deploy Required input 'target' is missing.");
});

test("in a narrow window the runs heading stays visible and the active run scrolls into view", async ({ page }) => {
  await page.setViewportSize({ width: 760, height: 900 });
  // Twenty runs: far taller than the runs pane in the stacked layout.
  const many = Array.from({ length: 20 }, (_, i) => run(String(200 + i), CI.id, CI.name, {
    created_at: `2026-12-12T10:${String(10 + i).padStart(2, "0")}:00Z`,
    head_branch: i === 7 ? "feature/a-really-long-branch-name-from-an-agent-session" : "main",
  }));
  await start(page, many);
  await page.keyboard.press("Enter");
  const list = page.getByRole("listbox", { name: "Runs" });
  await expect(list).toBeFocused();
  const heading = page.getByRole("region", { name: "Runs pane" }).getByRole("heading", { name: "Runs" });
  const inside = async (locator: ReturnType<Page["locator"]>) => {
    const pane = await page.getByRole("region", { name: "Runs pane" }).boundingBox();
    const box = await locator.boundingBox();
    if (pane === null || box === null) return false;
    return box.y >= pane.y - 0.5 && box.y + box.height <= pane.y + pane.height + 0.5;
  };
  for (let i = 0; i < 12; i++) await page.keyboard.press("j");
  const active = page.locator(".actions-list .actions-row.selected").last();
  await expect(active).toHaveId("run-207");
  await expect.poll(() => inside(active)).toBe(true);
  await expect.poll(() => inside(heading)).toBe(true);
  // The focused list's ring is inside the pane, top and bottom.
  await expect.poll(() => inside(list)).toBe(true);
  // A long branch shrinks with an ellipsis: the duration after it stays inside the row.
  const meta = await active.locator(".actions-run-meta").boundingBox();
  const duration = await active.locator(".actions-run-meta > span").last().boundingBox();
  if (meta === null || duration === null) throw new Error("missing box");
  expect(duration.x + duration.width).toBeLessThanOrEqual(meta.x + meta.width + 0.5);
});

async function openRun(page: Page, downs: number) {
  await page.keyboard.press("Enter");
  for (let i = 0; i < downs; i++) await page.keyboard.press("j");
  await page.keyboard.press("Enter");
  const pane = page.getByRole("region", { name: "Run detail" });
  await expect(pane).toBeFocused();
  return pane;
}

test("a failed run is re-run, failed jobs or all, and acceptance shows apart from the run", async ({ page }) => {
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
  // Accepting the command does not make the run look restarted.
  await expect(page.locator(`#run-${FAILED_RUN.id}`)).toContainText("failure");
});

test("a running run is cancelled; a refused cancel says why; an older attempt has no controls", async ({ page }) => {
  const running = run("105", CI.id, CI.name, {
    status: "in_progress", conclusion: null, completed_at: null, attempt: 2, created_at: "2026-12-12T10:09:00Z",
  });
  await start(page, [running], { ...detail(running.id), attempt: 2, jobs: [] });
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
