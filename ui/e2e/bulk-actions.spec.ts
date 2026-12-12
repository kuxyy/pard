import { expect, test, type Page } from "@playwright/test";
import {
  answer,
  calls,
  EMPTY_SNAPSHOT,
  failure,
  issueView,
  itemView,
  manySnapshot,
  mockIpc,
  projectView,
  ROADMAP,
  snap,
} from "./tauri-mock.ts";
import { medianOf, timeKey } from "./timing.ts";

// Multi-select (X, Shift ranges by keyboard and mouse, Esc/Clear) and bulk actions (S, P,
// Shift+C) including cross-project option mapping, error recovery, virtualization and the 50 ms
// budget for 50 selected issues (milestone 4).

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

const OPS = projectView("PVT_ops", "Ops", {
  status: [
    ["To Do", "Todo"],
    ["Done", "Done"],
  ],
  priorityName: "Severity",
  priority: [
    ["Critical", "Urgent"],
    ["High", "High"],
    ["Low", "Low"],
  ],
});

function withSnapshot(
  page: Page,
  snapshot: unknown,
  projects = [{ id: "PVT_roadmap", title: "Roadmap" }],
) {
  return mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"], projects },
    available_sources: { repos: [], projects: [] },
    set_sources: null,
    sign_out: null,
    snapshot,
    fetch: EMPTY_SNAPSHOT,
  });
}

const SMALL = {
  issues: [
    { ...issueView(1, "Fix the sync loop"), updated_at: "2026-12-09T05:00:00Z" },
    { ...issueView(2, "Write the list docs"), updated_at: "2026-12-09T04:00:00Z" },
    { ...issueView(3, "Add bulk status"), updated_at: "2026-12-09T03:00:00Z" },
    { ...issueView(4, "Polish focus rings"), updated_at: "2026-12-09T02:00:00Z" },
  ],
  project_items: [
    itemView(1, "PVT_roadmap", { Status: "Todo", Priority: "P1" }),
    itemView(2, "PVT_roadmap", { Status: "Todo", Priority: "P2" }),
    itemView(3, "PVT_roadmap", { Status: "In progress", Priority: "P1" }),
    itemView(4, "PVT_roadmap", { Status: "In progress" }),
  ],
  projects: [ROADMAP],
};

const CROSS_PROJECT = {
  issues: [
    { ...issueView(1, "Roadmap task"), updated_at: "2026-12-09T05:00:00Z" },
    { ...issueView(2, "Ops task"), updated_at: "2026-12-09T04:00:00Z" },
    { ...issueView(3, "Unassigned project task"), updated_at: "2026-12-09T03:00:00Z" },
  ],
  project_items: [
    itemView(1, "PVT_roadmap", { Status: "Todo", Priority: "P2" }),
    itemView(2, "PVT_ops", { Status: "To Do", Severity: "Low" }),
  ],
  projects: [ROADMAP, OPS],
};

const issues = (page: Page) => page.getByRole("listbox", { name: "Issues" });
const focused = (page: Page) => issues(page).locator('[role="option"][aria-selected="true"]');
const checkedRows = (page: Page) => issues(page).locator('[role="option"][data-checked="true"]');
const row = (page: Page, n: number) => issues(page).locator(`[data-key="kuxyy/pard#${n}"]`);
const bar = (page: Page) => page.getByRole("toolbar", { name: "Bulk actions" });
const menu = (page: Page) => page.locator(".field-menu");
const menuOptions = (page: Page) => menu(page).getByRole("option");

test("X, Shift+J/K, mouse checkbox, Shift+Click, and Esc/Clear manage selection", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await expect(focused(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await expect(bar(page)).toHaveCount(0);

  // X toggles focused row and shows the selection toolbar.
  await page.keyboard.press("x");
  await expect(bar(page)).toBeVisible();
  await expect(bar(page).locator(".selection-count")).toHaveText("1 selected");
  await expect(checkedRows(page)).toHaveCount(1);
  await expect(row(page, 1)).toHaveAttribute("data-checked", "true");

  // Shift+J extends across group headers (Todo -> In progress); Shift+K shrinks back.
  await page.keyboard.press("Shift+J");
  await page.keyboard.press("Shift+J");
  await expect(bar(page).locator(".selection-count")).toHaveText("3 selected");
  await expect(focused(page)).toHaveAttribute("data-key", "kuxyy/pard#3");
  await expect(checkedRows(page)).toHaveCount(3);
  await snap(page, "test-results/bulk-selection-bar.png");

  await page.keyboard.press("Shift+K");
  await expect(bar(page).locator(".selection-count")).toHaveText("2 selected");
  await expect(focused(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
  await expect(row(page, 3)).not.toHaveAttribute("data-checked", "true");

  // Esc clears selection and keeps focus on the list.
  await page.keyboard.press("Escape");
  await expect(bar(page)).toHaveCount(0);
  await expect(checkedRows(page)).toHaveCount(0);
  await expect(issues(page)).toBeFocused();

  // Mouse checkbox toggle + Shift+Click range select + Clear button.
  await row(page, 1).locator(".row-check").click();
  await expect(bar(page).locator(".selection-count")).toHaveText("1 selected");
  await row(page, 4).click({ modifiers: ["Shift"] });
  await expect(bar(page).locator(".selection-count")).toHaveText("4 selected");
  await expect(checkedRows(page)).toHaveCount(4);

  await bar(page).getByRole("button", { name: /Clear/ }).click();
  await expect(bar(page)).toHaveCount(0);
  await expect(issues(page)).toBeFocused();
});

test("bulk S and P map options correctly across different Projects and skip unmatched items", async ({ page }) => {
  await withSnapshot(page, CROSS_PROJECT, [
    { id: "PVT_roadmap", title: "Roadmap" },
    { id: "PVT_ops", title: "Ops" },
  ]);
  await page.goto("/");
  await expect(focused(page)).toBeVisible();

  // Select all 3 issues (Roadmap, Ops, and no-Project).
  await page.keyboard.press("x");
  await page.keyboard.press("Shift+J");
  await page.keyboard.press("Shift+J");
  await expect(bar(page).locator(".selection-count")).toHaveText("3 selected");

  // Bulk S -> Done: sends each Project's own optionId, skips issue #3 (no Project).
  await page.keyboard.press("s");
  await expect(menu(page)).toHaveAttribute("aria-label", "Set status of 3 issues");
  await snap(page, "test-results/bulk-field-menu.png");
  await page.keyboard.type("done");
  await expect(menuOptions(page)).toHaveText(["Done"]);
  await page.keyboard.press("Enter");

  await expect(menu(page)).toHaveCount(0);
  await expect(issues(page)).toBeFocused();
  await expect(row(page, 1)).toHaveAttribute("aria-description", "Done. Saving to GitHub…");
  await expect(row(page, 2)).toHaveAttribute("aria-description", "Done. Saving to GitHub…");
  await expect(row(page, 3)).toHaveAttribute("aria-description", "No status");
  await expect(page.locator(".field-note")).toHaveText("Updated 2 issues; 1 skipped (no matching status).");

  expect(await calls(page, "set_issue_field")).toEqual([
    {
      cmd: "set_issue_field",
      args: { issueId: "I_1", projectId: "PVT_roadmap", role: "Status", optionId: "PVT_roadmap_status_3" },
    },
    {
      cmd: "set_issue_field",
      args: { issueId: "I_2", projectId: "PVT_ops", role: "Status", optionId: "PVT_ops_status_1" },
    },
  ]);

  // Bulk P -> P1 (High) maps semantically to Ops's "High" (PVT_ops_priority_1) on field "Severity".
  await page.keyboard.press("p");
  await expect(menu(page)).toHaveAttribute("aria-label", "Set priority of 3 issues");
  await page.keyboard.type("p1");
  await expect(menuOptions(page)).toHaveText(["P1"]);
  await page.keyboard.press("Enter");

  await expect(row(page, 1).locator(".priority-marker")).toHaveAttribute("aria-label", "P1");
  await expect(row(page, 2).locator(".priority-marker")).toHaveAttribute("aria-label", "High");
  const fieldCalls = await calls(page, "set_issue_field");
  expect(fieldCalls.slice(2)).toEqual([
    {
      cmd: "set_issue_field",
      args: { issueId: "I_1", projectId: "PVT_roadmap", role: "Priority", optionId: "PVT_roadmap_priority_1" },
    },
    {
      cmd: "set_issue_field",
      args: { issueId: "I_2", projectId: "PVT_ops", role: "Priority", optionId: "PVT_ops_priority_1" },
    },
  ]);
});

test("bulk Shift+C closes open/mixed issues and reopens when all selected are closed", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await expect(focused(page)).toBeVisible();

  // Select #1 and #2.
  await page.keyboard.press("x");
  await page.keyboard.press("Shift+J");
  await expect(bar(page).getByRole("button", { name: /Close/ })).toBeVisible();

  // Shift+C closes both in one batch.
  await page.keyboard.press("Shift+C");
  expect(await calls(page, "set_issue_state")).toEqual([
    { cmd: "set_issue_state", args: { issueId: "I_1", issueState: "Closed" } },
    { cmd: "set_issue_state", args: { issueId: "I_2", issueState: "Closed" } },
  ]);
  // Toolbar button flips to Reopen since all selected issues are now Closed.
  await expect(bar(page).getByRole("button", { name: /Reopen/ })).toBeVisible();

  // Clicking Reopen reopens both.
  await bar(page).getByRole("button", { name: /Reopen/ }).click();
  expect((await calls(page, "set_issue_state")).slice(2)).toEqual([
    { cmd: "set_issue_state", args: { issueId: "I_1", issueState: "Open" } },
    { cmd: "set_issue_state", args: { issueId: "I_2", issueState: "Open" } },
  ]);
  await expect(bar(page).getByRole("button", { name: /Close/ })).toBeVisible();
});

test("partial bulk failure rolls back only failed items and shows the reason", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await expect(focused(page)).toBeVisible();

  // Make set_issue_field fail only for I_2, while I_1 succeeds.
  await page.evaluate(() => {
    const tauri = (window as unknown as { __TAURI_INTERNALS__: { invoke: (cmd: string, args?: Record<string, unknown>) => Promise<unknown> } }).__TAURI_INTERNALS__;
    const orig = tauri.invoke;
    tauri.invoke = async (cmd, args) => {
      if (cmd === "set_issue_field" && args?.issueId === "I_2") {
        throw "Roadmap write denied";
      }
      return orig(cmd, args);
    };
  });
  await answer(page, "fetch", {
    issues: [],
    project_items: [SMALL.project_items[1]],
    projects: [],
  });

  await page.keyboard.press("x");
  await page.keyboard.press("Shift+J");
  await page.keyboard.press("s");
  await page.keyboard.type("done");
  await page.keyboard.press("Enter");

  // Error note shown; I_2 rolled back to Todo while I_1 stays Done (pending).
  await expect(page.locator(".field-note")).toHaveText("Could not update 1 of 2 issues: Roadmap write denied");
  await expect(row(page, 1)).toHaveAttribute("aria-description", "Done. Saving to GitHub…");
  await expect(row(page, 2)).toHaveAttribute("aria-description", "Todo");
  expect((await calls(page, "fetch")).at(-1)?.args).toEqual({
    entity: "ProjectItems",
    ids: ["PVTI_PVT_roadmap_2"],
  });
});

test("bulk failure on all items rolls back all of them with a single batched fetch", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await expect(focused(page)).toBeVisible();
  await answer(page, "set_issue_field", failure("Project is archived"));
  await answer(page, "fetch", {
    issues: [],
    project_items: [SMALL.project_items[0], SMALL.project_items[1]],
    projects: [],
  });

  await page.keyboard.press("x");
  await page.keyboard.press("Shift+J");
  await page.keyboard.press("s");
  await page.keyboard.type("done");
  await page.keyboard.press("Enter");

  await expect(page.locator(".field-note")).toHaveText("Could not update 2 of 2 issues: Project is archived");
  await expect(row(page, 1)).toHaveAttribute("aria-description", "Todo");
  await expect(row(page, 2)).toHaveAttribute("aria-description", "Todo");
  expect((await calls(page, "fetch")).at(-1)?.args).toEqual({
    entity: "ProjectItems",
    ids: ["PVTI_PVT_roadmap_1", "PVTI_PVT_roadmap_2"],
  });
});

test("bulk status change on 50 selected issues in a 2,000-issue virtualized list shows in under 50 ms", async ({ page }) => {
  await withSnapshot(page, manySnapshot(2000));
  await page.goto("/");
  await expect(focused(page)).toBeVisible();

  // Select 50 issues via keyboard (X + 49x Shift+ArrowDown), verifying virtualization holds.
  await page.keyboard.press("x");
  for (let i = 0; i < 49; i++) {
    await page.keyboard.press("Shift+ArrowDown");
  }
  await expect(bar(page).locator(".selection-count")).toHaveText("50 selected");
  // List stays virtualized (well under 60 DOM rows out of 2,000 issues).
  expect(await issues(page).locator(".issue-row, .group-row").count()).toBeLessThan(60);

  const focusedKey = (await focused(page).getAttribute("data-key")) ?? "";

  const median = await medianOf("bulk status on 50 selected issues (2,000 total), Enter to DOM", async () => {
    const now = (await focused(page).getAttribute("aria-description")) ?? "";
    const target = now.startsWith("Done") ? "Todo" : "Done";
    await page.keyboard.press("s");
    await page.keyboard.type(target.toLowerCase());
    await expect(menuOptions(page)).toHaveText([target]);
    return timeKey(
      page,
      "Enter",
      ({ key, target }) =>
        document.querySelector(`[data-key="${key}"]`)?.getAttribute("aria-description")?.startsWith(target) === true,
      { key: focusedKey, target },
    );
  });
  expect(median).toBeLessThan(50);

  // Focus and selection are preserved after bulk update, and list remains virtualized.
  await expect(focused(page)).toHaveAttribute("data-key", focusedKey);
  await expect(focused(page)).toBeInViewport();
  await expect(bar(page).locator(".selection-count")).toHaveText("50 selected");
  expect(await issues(page).locator(".issue-row, .group-row").count()).toBeLessThan(60);
});
