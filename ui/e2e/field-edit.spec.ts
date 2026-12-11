import { expect, test, type Page } from "@playwright/test";
import {
  answer,
  calls,
  EMPTY_SNAPSHOT,
  emit,
  failure,
  issueView,
  itemView,
  manySnapshot,
  mockIpc,
  ROADMAP,
  tokenRgb,
} from "./tauri-mock.ts";

// S and P set the status and priority of an issue in its first chosen Project (docs/prd.md ›
// Keyboard), shown at once and sent by the engine in the background (ADR-0005).

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

function withSnapshot(page: Page, snapshot: unknown) {
  return mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"], projects: [{ id: "PVT_roadmap", title: "Roadmap" }] },
    available_sources: { repos: [], projects: [] },
    set_sources: null,
    sign_out: null,
    snapshot,
    fetch: EMPTY_SNAPSHOT,
  });
}

const SMALL = {
  issues: [
    { ...issueView(1, "Fix the sync loop"), updated_at: "2026-12-08T12:00:00Z" },
    { ...issueView(2, "Write the list docs"), updated_at: "2026-12-07T00:00:00Z" },
    { ...issueView(3, "Not in a Project"), updated_at: "2026-12-06T00:00:00Z" },
  ],
  project_items: [
    itemView(1, "PVT_roadmap", { Status: "Todo", Priority: "P1" }),
    itemView(2, "PVT_roadmap", { Status: "In progress" }),
  ],
  projects: [ROADMAP],
};

const issues = (page: Page) => page.getByRole("listbox", { name: "Issues" });
const selected = (page: Page) => issues(page).locator('[role="option"][aria-selected="true"]');
const row = (page: Page, n: number) => issues(page).locator(`[data-key="kuxyy/pard#${n}"]`);
const menu = (page: Page) => page.locator(".field-menu");
const menuOptions = (page: Page) => menu(page).getByRole("option");
const detail = (page: Page) => page.locator(".issue-detail");

/** Focuses the list's row of issue `n`. */
async function focusRow(page: Page, n: number) {
  await expect(issues(page)).toBeVisible();
  await row(page, n).click();
  await expect(selected(page)).toHaveAttribute("data-key", `kuxyy/pard#${n}`);
}

test("S on the focused row opens the status menu, and Enter changes the status at once", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await focusRow(page, 1);

  await page.keyboard.press("s");
  await expect(menu(page)).toBeVisible();
  await expect(menu(page)).toHaveAttribute("aria-label", "Set status of kuxyy/pard#1");
  await expect(menu(page).getByRole("combobox")).toBeFocused();
  // The Project's options in its order, then the clearing option, with a check on the current one.
  await expect(menuOptions(page)).toHaveText(["Backlog", "Todo", "In progress", "Done", "No status"]);
  // role="option" takes no aria-checked (WAI-ARIA 1.2): the current value is in its name.
  await expect(menu(page).locator("[aria-checked]")).toHaveCount(0);
  await expect(menu(page).getByRole("option", { name: "Todo, current value", exact: true })).toHaveText("Todo");
  await expect(menu(page).getByRole("option", { selected: true })).toHaveText("Todo");
  // design.md › Menu with search: 210 px wide, a 36 px search, 32 px options.
  expect((await menu(page).boundingBox())?.width).toBe(210);
  expect((await menu(page).getByRole("combobox").boundingBox())?.height).toBe(36);
  expect((await menuOptions(page).first().boundingBox())?.height).toBe(32);
  await page.screenshot({ path: "test-results/field-menu-status.png" });

  // The arrows move, typing filters.
  await page.keyboard.press("ArrowDown");
  await expect(menu(page).getByRole("option", { selected: true })).toHaveText("In progress");
  await page.keyboard.type("don");
  await expect(menuOptions(page)).toHaveText(["Done"]);
  await page.keyboard.press("Enter");

  // Closed, the focus back on the list, the row already in Done, waiting for GitHub.
  await expect(menu(page)).toHaveCount(0);
  await expect(issues(page)).toBeFocused();
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await expect(selected(page)).toHaveAttribute("aria-description", "Done. Saving to GitHub…");
  await expect(selected(page).locator(".write-mark.sending")).toBeVisible();
  expect(await calls(page, "set_issue_field")).toEqual([
    {
      cmd: "set_issue_field",
      args: { issueId: "I_1", projectId: "PVT_roadmap", role: "Status", optionId: "PVT_roadmap_status_3" },
    },
  ]);
  await page.screenshot({ path: "test-results/field-write-pending.png" });

  // GitHub confirms: the engine's copy has no write left.
  await answer(page, "fetch", { issues: [], project_items: [itemView(1, "PVT_roadmap", { Status: "Done", Priority: "P1" })], projects: [] });
  await emit(page, "changed", { entity: "ProjectItems", ids: ["PVTI_PVT_roadmap_1"] });
  await expect(selected(page)).toHaveAttribute("aria-description", "Done");
  await expect(selected(page).locator(".write-mark")).toHaveCount(0);
});

test("the first row, focused by default, keeps the focus when its new status moves it", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  // Nothing chosen yet: the first issue of the first group (Todo) is focused.
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await page.keyboard.press("s");
  await page.keyboard.type("done");
  await page.keyboard.press("Enter");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await expect(selected(page)).toHaveAttribute("aria-description", "Done. Saving to GitHub…");
});

test("P sets the priority, Esc closes with nothing changed and the focus goes back", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await focusRow(page, 2);

  await page.keyboard.press("p");
  await expect(menuOptions(page)).toHaveText(["No priority", "P0", "P1", "P2", "P3"]);
  await expect(menu(page).getByRole("option", { name: "No priority, current value", exact: true })).toBeVisible();
  await expect(menu(page).getByRole("option", { name: "P0", exact: true })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(menu(page)).toHaveCount(0);
  await expect(issues(page)).toBeFocused();
  expect(await calls(page, "set_issue_field")).toEqual([]);

  // A click picks too.
  await page.keyboard.press("P");
  await menu(page).getByRole("option", { name: "P0" }).click();
  await expect(row(page, 2).locator(".priority-marker")).toHaveAttribute("aria-label", "P0");
  expect((await calls(page, "set_issue_field"))[0]?.args).toEqual({
    issueId: "I_2",
    projectId: "PVT_roadmap",
    role: "Priority",
    optionId: "PVT_roadmap_priority_0",
  });
});

test("in the detail, S, P and a click on the value open the menus under the field", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await focusRow(page, 1);
  await page.keyboard.press("Enter");
  await expect(detail(page)).toBeVisible();

  await page.keyboard.press("p");
  await expect(menu(page)).toHaveAttribute("aria-label", "Set priority of kuxyy/pard#1");
  const field = page.getByRole("button", { name: "Priority: P1. Change" });
  const fieldBox = await field.boundingBox();
  const menuBox = await menu(page).boundingBox();
  expect(menuBox && fieldBox && Math.round(menuBox.y - (fieldBox.y + fieldBox.height))).toBe(4);
  await page.keyboard.press("Escape");
  await expect(menu(page)).toHaveCount(0);
  await expect(detail(page)).toBeVisible();

  // Esc closed the menu, not the detail; the next Esc goes back.
  await page.getByRole("button", { name: "Status: Todo. Change" }).click();
  await expect(menu(page)).toHaveAttribute("aria-label", "Set status of kuxyy/pard#1");
  await page.keyboard.type("in pro");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "Status: In progress. Change" })).toBeFocused();
  await expect(detail(page).getByRole("status")).toHaveText("Saving to GitHub…");
  await page.screenshot({ path: "test-results/field-write-detail-pending.png" });
});

test("a change GitHub refused goes back, and the row and the detail say why", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await focusRow(page, 1);
  await page.keyboard.press("s");
  await page.keyboard.type("done");
  await page.keyboard.press("Enter");
  await expect(selected(page)).toHaveAttribute("aria-description", "Done. Saving to GitHub…");

  // The engine's Sender heard GitHub refuse: the item is back to Todo, with the reason.
  const reason = "Resource not accessible by integration";
  await answer(page, "fetch", {
    issues: [],
    project_items: [itemView(1, "PVT_roadmap", { Status: "Todo", Priority: "P1" }, { state: "Rejected", reason })],
    projects: [],
  });
  await emit(page, "changed", { entity: "ProjectItems", ids: ["PVTI_PVT_roadmap_1"] });
  await expect(selected(page)).toHaveAttribute("aria-description", `Todo. GitHub refused the change: ${reason}`);
  const mark = selected(page).locator(".write-mark.refused");
  await expect(mark).toHaveAttribute("title", `GitHub refused the change: ${reason}`);
  expect(await mark.evaluate((el) => getComputedStyle(el).backgroundColor)).toBe(await tokenRgb(page, "--danger"));

  await page.keyboard.press("Enter");
  const alert = detail(page).getByRole("alert");
  await expect(alert).toHaveText(`GitHub refused the change: ${reason}`);
  expect(await alert.evaluate((el) => getComputedStyle(el).color)).toBe(await tokenRgb(page, "--danger"));
  await expect(page.getByRole("button", { name: "Status: Todo. Change" })).toBeVisible();
  await page.screenshot({ path: "test-results/field-write-refused.png" });
});

test("a change the engine refuses goes back at once, with its reason where the menu was", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await answer(page, "set_issue_field", failure("Roadmap is no longer a chosen Project"));
  await answer(page, "fetch", { issues: [], project_items: [SMALL.project_items[0]], projects: [] });
  await focusRow(page, 1);
  await page.keyboard.press("s");
  await page.keyboard.type("done");
  await page.keyboard.press("Enter");

  await expect(page.locator(".field-note")).toHaveText("Roadmap is no longer a chosen Project");
  await expect(selected(page)).toHaveAttribute("aria-description", "Todo");
  expect((await calls(page, "fetch")).at(-1)?.args).toEqual({ entity: "ProjectItems", ids: ["PVTI_PVT_roadmap_1"] });
});

test("S on an issue in no chosen Project says so instead of opening", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await focusRow(page, 3);

  await page.keyboard.press("s");
  const note = page.locator(".field-note");
  await expect(note).toHaveText("kuxyy/pard#3 is in no chosen Project, so it has no status to set.");
  await expect(note).toHaveAttribute("role", "status");
  await expect(menu(page)).toHaveCount(0);
  await page.screenshot({ path: "test-results/field-note.png" });
  // Any key closes it, and still does what it does.
  await page.keyboard.press("k");
  await expect(note).toHaveCount(0);
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
  expect(await calls(page, "set_issue_field")).toEqual([]);
});

test("G then S still goes to the sources", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await focusRow(page, 1);
  await page.keyboard.press("g");
  await page.keyboard.press("s");
  await expect(page.getByRole("heading", { level: 1, name: "Sources" })).toBeVisible();
  await expect(menu(page)).toHaveCount(0);
});

test("with 2,000 issues a status change shows in under 50 ms", async ({ page }) => {
  await withSnapshot(page, manySnapshot(2000));
  await page.goto("/");
  await expect(selected(page)).toBeVisible();
  const key = await selected(page).getAttribute("data-key");
  await page.keyboard.press("s");
  await page.keyboard.type("done");
  await expect(menuOptions(page)).toHaveText(["Done"]);

  // Timed in the page: from the Enter keydown to the focused row's new status in the DOM.
  await page.evaluate((key) => {
    const w = window as unknown as Record<string, number>;
    window.addEventListener("keydown", () => (w.__enterAt = performance.now()), { capture: true, once: true });
    const done = () => document.querySelector(`[data-key="${key}"]`)?.getAttribute("aria-description")?.startsWith("Done");
    const observer = new MutationObserver(() => {
      if (!done()) return;
      observer.disconnect();
      w.__shownAt = performance.now();
    });
    observer.observe(document.body, { childList: true, subtree: true, attributes: true });
  }, key);
  await page.keyboard.press("Enter");
  await page.waitForFunction(() => "__shownAt" in window, undefined, { polling: "raf" });
  const shown = await page.evaluate(() => {
    const w = window as unknown as Record<string, number>;
    return (w.__shownAt ?? 0) - (w.__enterAt ?? 0);
  });
  console.log(`set a status with 2,000 issues: ${shown.toFixed(1)} ms from Enter to the new value in the DOM (Vite dev server)`);
  expect(shown).toBeLessThan(50);
  // The focus followed the issue to its new group, in view.
  await expect(selected(page)).toHaveAttribute("data-key", key ?? "");
  await expect(selected(page)).toBeInViewport();
});

test("picking the value the item already has never leaves it saving", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await focusRow(page, 1);
  await page.keyboard.press("s");
  await expect(menu(page).getByRole("option", { selected: true })).toHaveText("Todo");

  // While the menu is open, a read brings the item in Done (an agent moved it).
  const done = { issues: [], project_items: [itemView(1, "PVT_roadmap", { Status: "Done", Priority: "P1" })], projects: [] };
  await answer(page, "fetch", done);
  await emit(page, "changed", { entity: "ProjectItems", ids: ["PVTI_PVT_roadmap_1"] });
  await expect(selected(page)).toHaveAttribute("aria-description", "Done");

  // The menu still thinks Todo; the user picks Done, which the engine already shows: nothing
  // is queued, so no `changed` follows.
  await answer(page, "set_issue_field", false);
  await page.keyboard.type("done");
  await page.keyboard.press("Enter");

  await expect(selected(page)).toHaveAttribute("aria-description", "Done");
  await expect(selected(page).locator(".write-mark")).toHaveCount(0);
  expect((await calls(page, "fetch")).at(-1)?.args).toEqual({ entity: "ProjectItems", ids: ["PVTI_PVT_roadmap_1"] });
});

test("a click inside the menu but on no option keeps the keys in the menu", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await focusRow(page, 1);
  await page.keyboard.press("Enter");
  await expect(detail(page)).toBeVisible();
  await page.keyboard.press("s");
  await page.keyboard.type("zzz");
  const empty = menu(page).getByText("No matches");
  await expect(empty).toBeVisible();

  await empty.click();

  await expect(menu(page).getByRole("combobox")).toBeFocused();
  // Esc closes the menu, not the detail behind it.
  await page.keyboard.press("Escape");
  await expect(menu(page)).toHaveCount(0);
  await expect(detail(page)).toBeVisible();
});
