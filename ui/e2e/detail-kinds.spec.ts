import { expect, test, type Page } from "@playwright/test";
import { calls, EMPTY_SNAPSHOT, issueView, mockIpc, PENDING } from "./tauri-mock.ts";

// Architecture rule 14: a detail the person can open from a list is already in memory. Each kind
// opens on its first frame from what is cached, with its body and no "reading" state, while the
// engine's revalidation (never answered here) is still out. Pull requests are in
// instant-detail.spec.ts; the engine side of every kind is crates/engine/tests/detail_kinds.rs.

const REPO = "kuxyy/pard";
const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

function runView(id: string) {
  return {
    id,
    node_id: `WFR_${id}`,
    repo: REPO,
    workflow_id: "10",
    workflow_name: "CI",
    name: "CI",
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
    created_at: "2026-12-12T10:01:00Z",
    started_at: "2026-12-12T10:01:00Z",
    updated_at: "2026-12-12T10:01:30Z",
    completed_at: "2026-12-12T10:01:30Z",
    last_transition_at: null,
    last_active_observed_at: null,
  };
}

async function start(page: Page, snapshot: Record<string, unknown>, answers: Record<string, unknown> = {}) {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: [REPO] },
    available_sources: { repos: [] },
    snapshot: { ...EMPTY_SNAPSHOT, ...snapshot },
    fetch: EMPTY_SNAPSHOT,
    ...answers,
  });
  await page.goto("/");
}

test("an issue opens with its description on the first frame and asks the engine for nothing", async ({ page }) => {
  const issue = { ...issueView(1, "Cached issue"), body: "The **cached** description." };
  await start(page, { issues: [issue] });
  await expect(page.locator(".issue-row.active")).toBeVisible();
  await page.keyboard.press("Enter");
  const detail = page.getByRole("region", { name: `Issue ${REPO}#1` });
  await expect(detail.getByLabel("Description")).toContainText("The cached description.");
  await expect(detail.getByLabel("Description").locator("strong")).toHaveText("cached");
  await page.screenshot({ path: test.info().outputPath("issue-first-frame.png") });
  for (const cmd of ["request_pr_detail_all", "request_pr_detail", "actions_request_run_detail"]) {
    expect(await calls(page, cmd), cmd).toHaveLength(0);
  }
});

test("an Actions run opens with its cached jobs on the first frame, not 'Reading jobs'", async ({ page }) => {
  const cached = {
    repo: REPO,
    run_id: "101",
    attempt: 1,
    run: null,
    jobs: [
      {
        id: "899",
        run_id: "101",
        run_attempt: 1,
        repo: REPO,
        name: "lint",
        status: "completed",
        conclusion: "success",
        started_at: "2026-12-12T10:02:00Z",
        completed_at: "2026-12-12T10:02:40Z",
        html_url: "",
        steps: [],
      },
    ],
    jobs_read: { state: "complete" },
    log_job_id: null,
    log_tail: null,
  };
  await start(
    page,
    {
      issues: [issueView(1)],
      actions_workflows: [
        { id: "10", node_id: "W_10", repo: REPO, name: "CI", path: ".github/workflows/ci.yml", state: "active", dispatchable: false, html_url: "", updated_at: "2026-12-12T00:00:00Z" },
      ],
      actions_runs: [runView("101")],
    },
    // The revalidation never answers: what shows comes from the cache alone.
    { actions_run_detail: cached, actions_request_run_detail: PENDING },
  );
  await expect(page.locator(".issue-row.active")).toBeVisible();
  await page.keyboard.press("g");
  await page.keyboard.press("a");
  await expect(page.getByRole("listbox", { name: "Runs" })).toBeFocused();
  await page.keyboard.press("Enter");
  const pane = page.getByRole("region", { name: "Run detail" });
  await expect(pane.getByRole("button", { name: /lint/ })).toBeVisible();
  await expect(pane.getByText("Reading jobs")).toHaveCount(0);
  await page.screenshot({ path: test.info().outputPath("run-first-frame.png") });
});
