import { expect, test, type Page } from "@playwright/test";
import {
  answer,
  calls,
  EMPTY_SNAPSHOT,
  emit,
  failure,
  milestoneView,
  mockIpc,
  planningView,
  plannedView,
  PARD_PLANNING,
} from "./tauri-mock.ts";

// S, P, M and Shift+E set an issue's own status, priority, milestone and estimate (ADR-0012):
// shown at once, sent as one `set_issue_planning` call, settled by the engine's `changed`.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

function start(page: Page, snapshot: Record<string, unknown>, extra: Record<string, unknown> = {}) {
  return mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"], projects: [] },
    available_sources: { repos: [], projects: [] },
    set_sources: null,
    sign_out: null,
    snapshot: { ...EMPTY_SNAPSHOT, ...snapshot },
    fetch: EMPTY_SNAPSHOT,
    ...extra,
  });
}

const SMALL = {
  issues: [
    plannedView(1, "Fix the sync loop", { status: ["Todo", "Planned"], priority: "P1" }, { updated_at: "2026-12-08T12:00:00Z" }),
    plannedView(2, "Write the list docs", { status: ["In progress", "Started"] }, { updated_at: "2026-12-07T00:00:00Z" }),
    plannedView(3, "Not planned yet", {}, { updated_at: "2026-12-06T00:00:00Z" }),
  ],
  planning: [PARD_PLANNING],
  milestones: [
    milestoneView("kuxyy/pard", 1, "v2", "2999-03-01"),
    milestoneView("kuxyy/pard", 2, "v1", "2026-12-10"),
    milestoneView("kuxyy/pard", 3, "Someday"),
  ],
};

const issues = (page: Page) => page.getByRole("listbox", { name: "Issues" });
const selected = (page: Page) => issues(page).locator('[role="option"][aria-selected="true"]');
const row = (page: Page, n: number) => issues(page).locator(`[data-key="kuxyy/pard#${n}"]`);
const menu = (page: Page) => page.locator(".field-menu");
const menuOptions = (page: Page) => menu(page).getByRole("option");

async function focusRow(page: Page, n: number) {
  await expect(issues(page)).toBeVisible();
  await row(page, n).click();
  await expect(selected(page)).toHaveAttribute("data-key", `kuxyy/pard#${n}`);
}

test("S opens the status menu in GitHub's order and Enter sends one status change", async ({ page }) => {
  await start(page, SMALL);
  await page.goto("/");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await page.keyboard.press("s");
  await expect(menu(page)).toHaveAttribute("aria-label", "Set status of kuxyy/pard#1");
  await expect(menuOptions(page)).toHaveText(["Backlog", "Todo", "In progress", "Done", "Not planned"]);
  await page.keyboard.type("done");
  await page.keyboard.press("Enter");
  await expect(menu(page)).toHaveCount(0);
  expect(await calls(page, "set_issue_planning")).toEqual([
    { cmd: "set_issue_planning", args: { issueIds: ["I_1"], change: { kind: "Status", name: "Done" } } },
  ]);
  // Done closes the issue: it already shows closed, waiting for GitHub.
  await expect(row(page, 1)).toHaveAttribute("aria-description", /Done.*Saving to GitHub/);
  // GitHub confirms: the engine's copy has no write left.
  await answer(page, "fetch", { ...EMPTY_SNAPSHOT, issues: [plannedView(1, "Fix the sync loop", { status: ["Done", "Completed"], priority: "P1" })] });
  await emit(page, "changed", { entity: "Issues", ids: ["I_1"] });
  await expect(row(page, 1).locator(".write-mark")).toHaveCount(0);
});

test("P offers the repository's own priorities with a clearing choice, and sends the name or null", async ({ page }) => {
  await start(page, SMALL);
  await page.goto("/");
  await focusRow(page, 2);
  await page.keyboard.press("p");
  await expect(menuOptions(page)).toHaveText(["No priority", "P0", "P1", "P2", "P3"]);
  await page.keyboard.type("p0");
  await page.keyboard.press("Enter");
  await focusRow(page, 1);
  await page.keyboard.press("p");
  await page.keyboard.type("no priority");
  await page.keyboard.press("Enter");
  expect((await calls(page, "set_issue_planning")).map((c) => c.args)).toEqual([
    { issueIds: ["I_2"], change: { kind: "Priority", name: "P0" } },
    { issueIds: ["I_1"], change: { kind: "Priority", name: null } },
  ]);
});

test("M lists open milestones, dated first, and says when one is overdue", async ({ page }) => {
  await start(page, SMALL);
  await page.goto("/");
  await focusRow(page, 3);
  await page.keyboard.press("m");
  await expect(menuOptions(page)).toHaveText(["No milestone", "v1Dec 10 · overdue", "v2Mar 1, 2999", "Someday"]);
  await menuOptions(page).filter({ hasText: "v2" }).click();
  expect((await calls(page, "set_issue_planning")).map((c) => c.args)).toEqual([
    { issueIds: ["I_3"], change: { kind: "Milestone", title: "v2" } },
  ]);
});

test("Shift+E sets the estimate", async ({ page }) => {
  await start(page, SMALL);
  await page.goto("/");
  await focusRow(page, 3);
  await page.keyboard.press("Shift+E");
  await expect(menuOptions(page)).toHaveText(["No estimate", "S", "M", "L"]);
  await menuOptions(page).getByText("M", { exact: true }).click();
  expect((await calls(page, "set_issue_planning")).map((c) => c.args)).toEqual([
    { issueIds: ["I_3"], change: { kind: "Effort", name: "M" } },
  ]);
});

test("an engine refusal puts the issue back and says why", async ({ page }) => {
  await start(page, SMALL, { set_issue_planning: failure("rate limit exceeded") });
  await page.goto("/");
  await focusRow(page, 2);
  await page.keyboard.press("p");
  await page.keyboard.type("p0");
  await page.keyboard.press("Enter");
  await expect(page.getByText("rate limit exceeded")).toBeVisible();
  await expect(row(page, 2).locator("[aria-label^='P0']")).toHaveCount(0);
});

test("a selection over two repositories offers what only one has, disabled with the reason", async ({ page }) => {
  await start(
    page,
    {
      issues: [
        plannedView(1, "Pard issue", { status: ["Todo", "Planned"] }),
        { ...plannedView(2, "Web issue", { status: ["Todo", "Planned"] }), repo: "acme/web", node_id: "I_w2" },
      ],
      planning: [PARD_PLANNING, planningView("acme/web", { priority: null })],
    },
    { sources: { repos: ["kuxyy/pard", "acme/web"], projects: [] } },
  );
  await page.goto("/");
  await page.getByRole("button", { name: "All issues" }).click();
  await page.keyboard.press("x");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("x");
  await page.keyboard.press("p");
  await expect(menu(page)).toHaveAttribute("aria-label", "Set priority of 2 issues");
  await expect(menuOptions(page).filter({ hasText: "P0" })).toHaveAttribute("aria-disabled", "true");
  await menuOptions(page).filter({ hasText: "P0" }).hover();
  await expect(menu(page)).toContainText("acme/web has no Priority field");
});
