import { expect, test, type Page } from "@playwright/test";
import { expectHint } from "./tooltip.ts";
import { settled } from "./motion.ts";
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
  tokenRgb,
  snap,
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
const detail = (page: Page) => page.locator(".issue-detail");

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
  // Picking it by key or by click does nothing: the menu stays, with its reason.
  await page.keyboard.press("Enter");
  await menuOptions(page).filter({ hasText: "P0" }).click({ force: true });
  await expect(menu(page)).toContainText("acme/web has no Priority field");
  expect(await calls(page, "set_issue_planning")).toEqual([]);
});

test("the menu is 210 px wide with a 36 px search and 32 px options, and a click outside closes it", async ({ page }) => {
  await start(page, SMALL);
  await page.goto("/");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await page.keyboard.press("s");
  await settled(menu(page));
  expect((await menu(page).boundingBox())?.width).toBe(210);
  expect((await menu(page).getByRole("combobox").boundingBox())?.height).toBe(36);
  expect((await menuOptions(page).first().boundingBox())?.height).toBe(32);
  await expect(menu(page).getByRole("option", { name: "Todo, current value", exact: true })).toBeVisible();
  await expect(menu(page).getByRole("option", { selected: true })).toHaveCSS("background-color", await tokenRgb(page, "--bg-hover-menu"));
  await snap(page, "test-results/field-menu-status.png");
  await page.locator(".filters").click({ position: { x: 4, y: 4 } });
  await expect(menu(page)).toHaveCount(0);
  expect(await calls(page, "set_issue_planning")).toEqual([]);
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
});

test("in the detail, S P M and Shift+E and a click on a value open the menus under the field", async ({ page }) => {
  await start(page, SMALL);
  await page.goto("/");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await page.keyboard.press("Enter");
  await expect(detail(page)).toBeVisible();
  // Status, Priority, Estimate, Milestone, in that order; an empty one says None quietly.
  const planningFields = detail(page).locator(
    '[data-edit="Status"], [data-edit="Priority"], [data-edit="Estimate"], [data-edit="Milestone"]',
  );
  await expect(planningFields).toHaveCount(4);
  expect(await planningFields.evaluateAll((els) => els.map((e) => e.getAttribute("data-edit")))).toEqual([
    "Status",
    "Priority",
    "Estimate",
    "Milestone",
  ]);
  await expect(page.getByRole("button", { name: "Estimate: none. Change" })).toHaveText("None");
  // Each name is level with its value.
  const offsets = await detail(page).locator(".side-field").evaluateAll((fields) =>
    fields.map((f) => {
      const middle = (part: string) => {
        const box = f.querySelector(part)?.getBoundingClientRect();
        return box === undefined ? NaN : box.top + box.height / 2;
      };
      return Math.abs(middle(".side-name") - middle(".side-value"));
    }),
  );
  expect(Math.max(...offsets.slice(0, 4))).toBeLessThan(0.5);

  await page.keyboard.press("p");
  await expect(menu(page)).toHaveAttribute("aria-label", "Set priority of kuxyy/pard#1");
  const field = page.getByRole("button", { name: "Priority: P1. Change" });
  const fieldBox = await field.boundingBox();
  await settled(menu(page));
  const menuBox = await menu(page).boundingBox();
  expect(menuBox && fieldBox && Math.round(menuBox.y - (fieldBox.y + fieldBox.height))).toBe(4);
  await page.keyboard.press("Escape");
  await expect(menu(page)).toHaveCount(0);
  await expect(detail(page)).toBeVisible();

  await page.keyboard.press("m");
  await expect(menu(page)).toHaveAttribute("aria-label", "Set milestone of kuxyy/pard#1");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Shift+E");
  await expect(menu(page)).toHaveAttribute("aria-label", "Set estimate of kuxyy/pard#1");
  await page.keyboard.press("Escape");

  await page.getByRole("button", { name: "Status: Todo. Change" }).click();
  await expect(menu(page)).toHaveAttribute("aria-label", "Set status of kuxyy/pard#1");
  await page.keyboard.type("in pro");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "Status: In progress. Change" })).toBeFocused();
  await expect(detail(page).getByRole("status")).toHaveText("Saving to GitHub…");
  expect((await calls(page, "set_issue_planning")).map((c) => c.args)).toEqual([
    { issueIds: ["I_1"], change: { kind: "Status", name: "In progress" } },
  ]);
  await snap(page, "test-results/field-write-detail-pending.png");
});

test("a change GitHub refused goes back, and the row and the detail say why", async ({ page }) => {
  await start(page, SMALL);
  await page.goto("/");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await page.keyboard.press("s");
  await page.keyboard.type("done");
  await page.keyboard.press("Enter");
  await expect(selected(page)).toHaveAttribute("aria-description", /Done.*Saving to GitHub…/);

  const reason = "Resource not accessible by integration";
  await answer(page, "fetch", {
    ...EMPTY_SNAPSHOT,
    issues: [plannedView(1, "Fix the sync loop", { status: ["Todo", "Planned"], priority: "P1" }, { write: { state: "Rejected", reason } })],
  });
  await emit(page, "changed", { entity: "Issues", ids: ["I_1"] });
  await expect(selected(page)).toHaveAttribute("aria-description", `Todo. GitHub refused the change: ${reason}`);
  const mark = selected(page).locator(".write-mark.refused");
  await expectHint(page, mark, `GitHub refused the change: ${reason}`);
  expect(await mark.evaluate((el) => getComputedStyle(el).backgroundColor)).toBe(await tokenRgb(page, "--danger"));
  await page.keyboard.press("Enter");
  await expect(detail(page).getByRole("alert")).toHaveText(`GitHub refused the change: ${reason}`);
  await expect(page.getByRole("button", { name: "Status: Todo. Change" })).toBeVisible();
});

test("picking the value the issue already has sends nothing and never leaves it saving", async ({ page }) => {
  await start(page, SMALL);
  await page.goto("/");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await page.keyboard.press("s");
  await expect(menu(page).getByRole("option", { selected: true })).toHaveText("Todo");
  await page.keyboard.press("Enter");
  expect(await calls(page, "set_issue_planning")).toEqual([]);
  await expect(selected(page).locator(".write-mark")).toHaveCount(0);
});

test("a click inside the menu but on no option keeps the keys in the menu", async ({ page }) => {
  await start(page, SMALL);
  await page.goto("/");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await page.keyboard.press("Enter");
  await page.keyboard.press("s");
  await page.keyboard.type("zzz");
  const empty = menu(page).getByText("No matches");
  await expect(empty).toBeVisible();
  await empty.click();
  await expect(menu(page).getByRole("combobox")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(menu(page)).toHaveCount(0);
  await expect(detail(page)).toBeVisible();
});

test("until a repository's options are read, its menus say so", async ({ page }) => {
  await start(page, { ...SMALL, planning: [] });
  await page.goto("/");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await page.keyboard.press("s");
  await expect(menu(page)).toContainText("Reading the options from GitHub…");
  // They fill in when the options arrive, with no second key press.
  await answer(page, "fetch", { ...EMPTY_SNAPSHOT, planning: [PARD_PLANNING] });
  await emit(page, "changed", { entity: "Planning", ids: ["kuxyy/pard"] });
  await expect(menuOptions(page)).toHaveText(["Backlog", "Todo", "In progress", "Done", "Not planned"]);
});
