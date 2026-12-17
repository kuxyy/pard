import { test, expect, type Page } from "@playwright/test";
import { calls, EMPTY_SNAPSHOT, mockIpc, milestoneView, snap, todoView, PARD_PLANNING } from "./tauri-mock.ts";
import { settled } from "./motion.ts";

async function start(page: Page, answers: Record<string, unknown> = {}) {
  await mockIpc(page, {
    app_info: { name: "pard", header: "less noise. more progress.", version: "0.1.0" },
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    snapshot: {
      ...EMPTY_SNAPSHOT,
      issues: [todoView(1, "First issue"), todoView(2, "Second issue"), todoView(3, "Third issue")],
      planning: [PARD_PLANNING],
      milestones: [milestoneView("kuxyy/pard", 1, "v1", "2999-01-01")],
    },
    fetch: EMPTY_SNAPSHOT,
    ...answers,
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeFocused();
}

async function command(page: Page, query: string) {
  await page.keyboard.press("Control+k");
  const search = page.getByRole("combobox", { name: "Search commands" });
  await expect(search).toBeFocused();
  await search.fill(query);
  await search.press("Enter");
  await expect(search).toHaveCount(0);
}

test("palette keeps letter shortcuts inside search and restores list focus on Escape", async ({ page }) => {
  await start(page);
  await page.keyboard.press("Meta+k");
  const search = page.getByRole("combobox", { name: "Search commands" });
  await expect(search).toBeFocused();
  await page.keyboard.type("gsx");
  await expect(search).toHaveValue("gsx");
  await page.keyboard.press("Tab");
  await expect(search).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeFocused();
  await command(page, "change status");
  await expect(page.getByRole("dialog", { name: /Set status of kuxyy/ })).toBeVisible();
});

test("palette selects filtered issues only and hands focus to the bulk field menu", async ({ page }) => {
  await start(page);
  await command(page, "search issues");
  await page.keyboard.type("ir");
  await page.keyboard.press("Enter");
  await command(page, "select all");
  await command(page, "change status");
  const field = page.getByRole("combobox", { name: "Find a status" });
  await expect(field).toBeFocused();
  await field.fill("In progress");
  await field.press("Enter");
  // One call for the whole selection.
  await expect.poll(async () => (await calls(page, "set_issue_planning")).map((call) => call.args))
    .toEqual([{ issueIds: ["I_1", "I_3"], change: { kind: "Status", name: "In progress" } }]);
});

test("the palette changes estimate and milestone, for the focused issue and for a selection", async ({ page }) => {
  await start(page);
  await command(page, "change estimate");
  await page.getByRole("option", { name: "L", exact: true }).click();
  await command(page, "change milestone");
  await page.getByRole("option", { name: /v1/ }).click();
  expect((await calls(page, "set_issue_planning")).map((call) => call.args)).toEqual([
    { issueIds: ["I_1"], change: { kind: "Effort", name: "L" } },
    { issueIds: ["I_1"], change: { kind: "Milestone", title: "v1" } },
  ]);
  await page.keyboard.press("x");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("x");
  await command(page, "change estimate for 2 issues");
  await page.getByRole("option", { name: "M", exact: true }).click();
  expect((await calls(page, "set_issue_planning")).at(-1)?.args).toEqual({
    issueIds: ["I_1", "I_2"],
    change: { kind: "Effort", name: "M" },
  });
});

test("palette follows the open detail and hands focus to the comment editor", async ({ page }) => {
  await start(page);
  await command(page, "open issue");
  await expect(page.locator(".issue-detail")).toBeVisible();
  await command(page, "add comment");
  await expect(page.locator(".comment-box .comment-input")).toBeFocused();
});

test("the palette is a 12 px surface with a 40 px search and 46 px options, and leaves with motion", async ({ page }) => {
  await start(page);
  await page.keyboard.press("Control+k");
  const dialog = page.locator(".palette-dialog");
  await settled(dialog);
  await expect(dialog).toHaveCSS("border-radius", "12px");
  await expect(dialog.locator(".palette-search-row")).toHaveCSS("height", "40px");
  await expect(dialog.locator(".palette-option").first()).toHaveCSS("height", "46px");
  await expect(dialog.locator(".palette-search-input")).toHaveCSS("font-size", "13px");
  await snap(page, test.info().outputPath("command-palette.png"));

  // Watched from inside the page, one frame after it is told to close: nothing races the 140 ms exit.
  await dialog.evaluate((element) => {
    new MutationObserver(() => {
      requestAnimationFrame(() => {
        const exit = element.getAnimations().map((motion) => {
          const frames = (motion.effect as KeyframeEffect).getKeyframes();
          const property = (motion as CSSTransition).transitionProperty;
          return `${property} to ${String(frames.at(-1)?.[property])}`;
        });
        Object.assign(window, { paletteExit: exit.sort() });
      });
    }).observe(element, { attributeFilter: ["data-state"] });
  });
  await page.keyboard.press("Escape");
  await expect
    .poll(() => page.evaluate(() => (window as unknown as { paletteExit?: string[] }).paletteExit))
    .toEqual(["opacity to 0", "scale to 0.96"]);
  await expect(page.locator(".palette-dialog")).toHaveCount(0);
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeFocused();
});

const options = [{
  repo: "kuxyy/pard",
  labels: [{ name: "bug", color: "d73a4a" }],
  assignees: [{ login: "alex", avatar_url: "" }],
}];

test("L applies a label to the selection with one command and preserves keyboard focus", async ({ page }) => {
  await start(page, { repo_issue_options: options, change_issue_labels: true });
  await page.keyboard.press("x");
  await page.keyboard.press("Shift+ArrowDown");
  const list = page.getByRole("listbox", { name: "Issues" });
  await expect(list.getByRole("option", { selected: true })).toHaveCount(2);
  await page.keyboard.press("l");
  const label = page.getByRole("combobox", { name: "Find a label" });
  await expect(label).toBeFocused();
  await expect(page.getByRole("option", { name: "bug", exact: true })).toBeVisible();
  await label.press("Enter");
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeFocused();
  expect((await calls(page, "change_issue_labels"))[0]?.args).toEqual({
    issueIds: expect.arrayContaining(["I_1", "I_2"]), add: ["bug"], remove: [],
  });
  await command(page, "change labels");
  await expect(page.getByRole("option", { name: "bug, current value" })).toBeVisible();
  await page.keyboard.press("Enter");
  await expect.poll(async () => (await calls(page, "change_issue_labels")).length).toBe(2);
  expect((await calls(page, "change_issue_labels"))[1]?.args).toEqual({
    issueIds: expect.arrayContaining(["I_1", "I_2"]), add: [], remove: ["bug"],
  });
});

test("the detail's assignee button and A share optimistic edits and restore focus", async ({ page }) => {
  await start(page, { repo_issue_options: options, change_issue_assignees: true });
  await page.keyboard.press("Enter");
  const button = page.getByRole("button", { name: "Change assignees" });
  await button.click();
  await page.getByRole("option", { name: "alex" }).click();
  await expect(page.locator(".assignee-list")).toContainText("alex");
  await expect(button).toBeFocused();
  await page.keyboard.press("a");
  await expect(page.getByRole("option", { name: "alex, current value" })).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(page.getByText("Unassigned", { exact: true })).toBeVisible();
});

for (const from of ["the list", "the board", "an open issue"]) {
  test(`the palette goes to releases from ${from}`, async ({ page }) => {
    await start(page);
    if (from === "the board") await command(page, "go to board");
    if (from === "an open issue") {
      await page.keyboard.press("Enter");
      await expect(page.getByRole("heading", { level: 1, name: "First issue" })).toBeVisible();
    }
    await command(page, "go to releases");
    await expect(page.locator(".app-title h1")).toHaveText("Releases");
    await expect(page.getByRole("listbox", { name: "Issues" })).toHaveCount(0);
  });
}
