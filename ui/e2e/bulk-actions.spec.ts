import { expect, test, type Locator, type Page } from "@playwright/test";
import {
  answer,
  calls,
  EMPTY_SNAPSHOT,
  failure,
  issueView,
  itemView,
  mockIpc,
  projectView,
  ROADMAP,
  snap,
  tokenRgb,
  openAllIssues,
} from "./tauri-mock.ts";
import { settled } from "./motion.ts";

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
const focused = (page: Page) => issues(page).locator('[role="option"].active');
const checkedRows = (page: Page) => issues(page).locator('[role="option"][data-checked="true"]');
const row = (page: Page, n: number) => issues(page).locator(`[data-key="kuxyy/pard#${n}"]`);
const bar = (page: Page) => page.getByRole("toolbar", { name: "Bulk actions" });
const menu = (page: Page) => page.locator(".field-menu");
const menuOptions = (page: Page) => menu(page).getByRole("option");
const pillCount = (page: Page) => bar(page).locator(".selection-count");
const tooltipLines = (page: Page) => page.getByRole("tooltip").locator(".tooltip-line");
const hint = (page: Page) => page.getByRole("menu", { name: "Selection actions" });
const hintLines = (page: Page) => hint(page).getByRole("menuitem");
const hintLine = (page: Page, name: string) => hint(page).getByRole("menuitem", { name, exact: true });

const CHECKED_LINES = [
  /^Status\s*S$/,
  /^Priority\s*P$/,
  /^Labels\s*L$/,
  /^Assignees\s*A$/,
  /^Close\s*Shift\s*C$/,
];

/** `--delay-tooltip-rest`: how long the pointer rests on a checked row before its hint. */
const REST_MS = 1000;
/** Longer than every tooltip delay, so that one that was going to show has shown. */
const PAST_TOOLTIP_DELAY_MS = 1500;

/** The middle of `target`, or `dx`/`dy` from its top left corner, in window coordinates. */
async function spot(target: Locator, dx?: number, dy?: number) {
  const box = await target.boundingBox();
  if (box === null) throw new Error("no box");
  return { x: Math.round(box.x + (dx ?? box.width / 2)), y: Math.round(box.y + (dy ?? box.height / 2)) };
}

/** How far the hint's left and top edges are from the pointer, once it has stopped growing. */
async function fromPointer(page: Page, pointer: { x: number; y: number }) {
  await settled(hint(page));
  const box = await hint(page).boundingBox();
  if (box === null) throw new Error("no box");
  return { left: box.x - pointer.x, top: box.y - pointer.y, right: box.x + box.width - pointer.x };
}

/** Close or Reopen, as a checked row's hint names it; the pointer is moved away afterwards. */
async function expectStateAction(page: Page, name: "Close" | "Reopen") {
  await row(page, 1).hover();
  await expect(hintLines(page).last()).toHaveText(new RegExp(`^${name}`));
  await page.mouse.move(0, 0);
  await expect(hint(page)).toHaveCount(0);
}

test("X, Shift+J/K, mouse checkbox, Shift+Click, and Esc/Clear manage selection", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await expect(focused(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await expect(bar(page)).toHaveCount(0);

  // X toggles focused row and shows the selection pill.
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
  // Only selected rows are tinted, with no border; a ring says which of them the keys are on.
  const highlight = (n: number) =>
    row(page, n).evaluate((el) => {
      const style = getComputedStyle(el, "::before");
      return { fill: style.backgroundColor, border: style.borderTopWidth, ring: style.outlineStyle };
    });
  const tinted = await tokenRgb(page, "--bg-selected-rest");
  await expect.poll(() => highlight(1)).toEqual({ fill: tinted, border: "0px", ring: "none" });
  await expect.poll(() => highlight(3)).toEqual({ fill: tinted, border: "0px", ring: "solid" });
  await snap(page, "test-results/bulk-selection.png");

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
  await openAllIssues(page);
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
  await expectStateAction(page, "Close");

  // Shift+C closes both in one batch.
  await page.keyboard.press("Shift+C");
  expect(await calls(page, "set_issue_state")).toEqual([
    { cmd: "set_issue_state", args: { issueId: "I_1", issueState: "Closed" } },
    { cmd: "set_issue_state", args: { issueId: "I_2", issueState: "Closed" } },
  ]);
  // The checked rows' hint flips to Reopen since all selected issues are now Closed.
  await expectStateAction(page, "Reopen");

  // Shift+C again reopens both.
  await page.keyboard.press("Shift+C");
  expect((await calls(page, "set_issue_state")).slice(2)).toEqual([
    { cmd: "set_issue_state", args: { issueId: "I_1", issueState: "Open" } },
    { cmd: "set_issue_state", args: { issueId: "I_2", issueState: "Open" } },
  ]);
  await expectStateAction(page, "Close");
});

test("partial bulk failure rolls back only failed items and shows the reason", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await expect(focused(page)).toBeVisible();

  // Make set_issue_field fail only for I_2, while I_1 succeeds.
  await answer(page, "set_issue_field", { $byIssue: { I_2: failure("Roadmap write denied") }, fallback: true });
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

test("the pill floats centered at the bottom, has no tooltip on its count, opens the palette and clears", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.clock.install();
  await page.goto("/");
  await expect(focused(page)).toBeVisible();
  const area = page.locator(".issue-view");
  const before = await issues(page).boundingBox();

  await page.keyboard.press("x");
  await page.keyboard.press("Shift+J");
  await expect(pillCount(page)).toHaveText("2 selected");

  // Over the content: the list does not move or shrink.
  expect(await issues(page).boundingBox()).toEqual(before);
  await expect
    .poll(async () => {
      const [pill, box] = await Promise.all([bar(page).boundingBox(), area.boundingBox()]);
      if (!pill || !box) return null;
      return {
        offCenter: Math.round(Math.abs(pill.x + pill.width / 2 - (box.x + box.width / 2))),
        fromBottom: Math.round(box.y + box.height - (pill.y + pill.height)),
      };
    })
    .toEqual({ offCenter: 0, fromBottom: 16 });

  await expect(bar(page).getByRole("button")).toHaveText(["Commands", "Clear"]);

  await expect(pillCount(page)).not.toHaveAttribute("tabindex");
  await pillCount(page).hover();
  await page.clock.runFor(PAST_TOOLTIP_DELAY_MS);
  await expect(page.getByRole("tooltip")).toHaveCount(0);

  await bar(page).getByRole("button", { name: "Commands" }).hover();
  await expect(tooltipLines(page)).toHaveText([/^Commands\s*(Ctrl|⌘)\s*K$/]);
  await bar(page).getByRole("button", { name: "Clear" }).hover();
  await expect(tooltipLines(page)).toHaveText([/^Clear\s*Esc$/]);

  await bar(page).getByRole("button", { name: "Commands" }).click();
  const palette = page.getByRole("dialog", { name: "Command palette" });
  await expect(palette).toBeVisible();
  await expect(palette.getByText("Bulk actions")).toBeVisible();
  await snap(page, "test-results/bulk-pill-palette.png");
  // Closing it gives the keys back to the list, with the selection kept.
  await page.keyboard.press("Escape");
  await expect(palette).toHaveCount(0);
  await expect(issues(page)).toBeFocused();
  await expect(pillCount(page)).toHaveText("2 selected");

  await bar(page).getByRole("button", { name: "Clear" }).click();
  await expect(bar(page)).toHaveCount(0);
  await expect(checkedRows(page)).toHaveCount(0);
  await expect(issues(page)).toBeFocused();
});

/** The empty stretch of a row or card, where no part has a hint of its own. */
async function hoverBody(target: Locator) {
  await target.page().mouse.move(0, 0);
  await target.hover({ position: { x: 4, y: 4 } });
}

/** A review picture of the hint with the pointer at the middle of a checked row or card. */
async function snapHintOverMiddle(page: Page, target: Locator, path: string) {
  const middle = await spot(target);
  await page.mouse.move(middle.x, middle.y);
  await settled(hint(page));
  await snap(page, path);
}

test("a checked row lists the selection's keys on hover; an unchecked one does not", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.clock.install();
  await page.goto("/");
  await expect(focused(page)).toBeVisible();
  const tooltip = hint(page);

  // Nothing checked: no tooltip.
  await hoverBody(row(page, 1));
  await page.clock.runFor(PAST_TOOLTIP_DELAY_MS);
  await expect(tooltip).toHaveCount(0);

  await page.keyboard.press("x");
  await hoverBody(row(page, 1));
  await expect(hintLines(page)).toHaveText(CHECKED_LINES);
  // It leaves the option's own description alone.
  await expect(row(page, 1)).not.toHaveAttribute("aria-describedby");
  await snapHintOverMiddle(page, row(page, 1), "test-results/bulk-row-tooltip.png");

  await hoverBody(row(page, 2));
  await page.clock.runFor(PAST_TOOLTIP_DELAY_MS);
  await expect(tooltip).toHaveCount(0);

  // A part with its own hint wins over the row's, and the row's comes back past it.
  await hoverBody(row(page, 1));
  await expect(hintLines(page)).toHaveText(CHECKED_LINES);
  // The hint lies over what is right of and below its spot, so come to the number from outside.
  await page.mouse.move(0, 0);
  await row(page, 1).locator(".issue-number").hover();
  await expect(page.getByRole("tooltip")).toHaveText("kuxyy/pard#1");
  await expect(tooltip).toHaveCount(0);
  await hoverBody(row(page, 1));
  await expect(hintLines(page)).toHaveText(CHECKED_LINES);

  // The context menu and a click take it away; neither is in the way.
  await row(page, 1).click({ button: "right", position: { x: 4, y: 4 } });
  await expect(page.getByRole("menu")).toBeVisible();
  await expect(tooltip).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toHaveCount(0);

  await hoverBody(row(page, 1));
  await expect(hintLines(page)).toHaveText(CHECKED_LINES);
  // Esc takes the hint away first, then clears the selection.
  await page.keyboard.press("Escape");
  await expect(tooltip).toHaveCount(0);
  await expect(bar(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(bar(page)).toHaveCount(0);
  await expect(tooltip).toHaveCount(0);
});

/** A checked first row on a paused clock, so that only `runFor` passes time. */
async function checkedRowOnPausedClock(page: Page, snapshot: unknown = SMALL) {
  await withSnapshot(page, snapshot);
  await page.clock.install();
  await page.goto("/");
  await expect(focused(page)).toBeVisible();
  await page.keyboard.press("x");
  await expect(row(page, 1)).toHaveAttribute("data-checked", "true");
  await page.clock.pauseAt(Date.now() + 60_000);
}

test("the hint opens at the resting pointer, after its longer delay and never in a streak", async ({ page }) => {
  await checkedRowOnPausedClock(page);
  const tooltip = hint(page);

  // Right after a tooltip, where a neighbouring one would come at once.
  await page.getByRole("navigation", { name: "Pages" }).getByRole("button", { name: "Inbox" }).hover();
  await page.clock.runFor(500);
  await expect(page.getByRole("tooltip")).toContainText("Inbox");

  const first = await spot(row(page, 1));
  await page.mouse.move(first.x, first.y);
  await page.clock.runFor(REST_MS - 1);
  await expect(tooltip).toHaveCount(0);
  // A pointer that moved on has not rested yet: the wait starts over.
  const second = { x: first.x + 40, y: first.y };
  await page.mouse.move(second.x, second.y);
  await page.clock.runFor(REST_MS - 1);
  await expect(tooltip).toHaveCount(0);
  // A tremor is still rest.
  await page.mouse.move(second.x + 1, second.y + 1);
  await page.clock.runFor(1);
  await expect(hintLines(page)).toHaveText(CHECKED_LINES);

  const gap = await fromPointer(page, second);
  expect(gap.left).toBeGreaterThan(0);
  expect(gap.top).toBeGreaterThan(8);
  expect(Math.hypot(gap.left, gap.top)).toBeLessThanOrEqual(24);
  // A menu surface, its lines menu items.
  await expect(tooltip).toHaveCSS("background-color", await tokenRgb(page, "--bg-menu"));
  await expect(hintLines(page).first()).toHaveCSS("height", "32px");

  // It goes as soon as the pointer moves, within the row or off it.
  await page.mouse.move(second.x + 20, second.y);
  await expect(tooltip).toHaveCount(0);
  await page.clock.runFor(REST_MS);
  await expect(tooltip).toHaveCount(1);
  await page.mouse.move(0, 0);
  await expect(tooltip).toHaveCount(0);

  // Near the right edge it flips to the pointer's left.
  const { width } = await row(page, 1).evaluate((el) => el.getBoundingClientRect());
  const edge = await spot(row(page, 1), width - 2);
  await page.mouse.move(edge.x, edge.y);
  await page.clock.runFor(REST_MS);
  await expect(tooltip).toHaveCount(1);
  const flipped = await fromPointer(page, edge);
  expect(flipped.right).toBeLessThan(0);
  expect(flipped.right).toBeGreaterThanOrEqual(-24);
});

test("a key or a button keeps the hint away until the pointer leaves the row; focus never opens it", async ({ page }) => {
  await checkedRowOnPausedClock(page);
  const tooltip = hint(page);
  const at = await spot(row(page, 1));
  const rest = async (dx: number) => {
    await page.mouse.move(at.x + dx, at.y);
    await page.clock.runFor(PAST_TOOLTIP_DELAY_MS);
  };

  // Keyboard focus: it stays on the list, moving the active row to the checked one.
  await page.keyboard.press("j");
  await page.keyboard.press("k");
  await expect(focused(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await expect(issues(page)).toBeFocused();
  await page.clock.runFor(PAST_TOOLTIP_DELAY_MS);
  await expect(tooltip).toHaveCount(0);

  const dismissals = {
    // A key the hint has no use for; a modifier alone is not one.
    key: () => page.keyboard.press("q"),
    button: async () => {
      // The middle button: a press with no click, which would open the issue.
      await page.mouse.down({ button: "middle" });
      await page.mouse.up({ button: "middle" });
    },
  };
  for (const [name, dismiss] of Object.entries(dismissals)) {
    await rest(0);
    await expect(tooltip, name).toHaveCount(1);
    await dismiss();
    await expect(tooltip, name).toHaveCount(0);
    await rest(30);
    await expect(tooltip, name).toHaveCount(0);
    await page.mouse.move(0, 0);
  }
  await rest(0);
  await expect(tooltip).toHaveCount(1);
});

test("scrolling takes the hint away until the pointer moves again", async ({ page }) => {
  await checkedRowOnPausedClock(page, MANY);
  const tooltip = hint(page);
  const at = await spot(row(page, 1));
  await page.mouse.move(at.x, at.y);
  await page.clock.runFor(REST_MS);
  await expect(tooltip).toHaveCount(1);
  await page.mouse.wheel(0, 8);
  await expect(tooltip).toHaveCount(0);
  await page.clock.runFor(PAST_TOOLTIP_DELAY_MS);
  await expect(tooltip).toHaveCount(0);
});

test("a checked card lists the selection's keys on hover, and still drags", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.clock.install();
  await page.goto("/");
  await expect(focused(page)).toBeVisible();
  await page.keyboard.press("g");
  await page.keyboard.press("b");
  const board = page.getByRole("listbox", { name: "Issues board" });
  const card = (n: number) => board.locator(`[data-key="kuxyy/pard#${n}"]`);
  await expect(card(1)).toBeVisible();
  const tooltip = hint(page);

  await page.keyboard.press("x");
  await hoverBody(card(1));
  await expect(hintLines(page)).toHaveText(CHECKED_LINES);
  await snapHintOverMiddle(page, card(1), "test-results/bulk-card-tooltip.png");

  await hoverBody(card(2));
  await page.clock.runFor(PAST_TOOLTIP_DELAY_MS);
  await expect(tooltip).toHaveCount(0);

  await hoverBody(card(1));
  await expect(hintLines(page)).toHaveText(CHECKED_LINES);
  // From where the pointer rests: the hint lies over the rest of the card.
  await card(1).dragTo(board.locator('[data-column="In progress"]'), { sourcePosition: { x: 4, y: 4 } });
  await expect.poll(async () => (await calls(page, "set_issue_field")).length).toBe(1);
});

const MANY = {
  issues: Array.from({ length: 40 }, (_, n) => ({
    ...issueView(n + 1, `Task ${n + 1}`),
    updated_at: `2026-12-09T${String(Math.floor((59 - n) / 60)).padStart(2, "0")}:${String((59 - n) % 60).padStart(2, "0")}:00Z`,
  })),
  project_items: Array.from({ length: 40 }, (_, n) => itemView(n + 1, "PVT_roadmap", { Status: "Todo" })),
  projects: [ROADMAP],
};

for (const view of ["list", "board"] as const) {
  test(`the last ${view === "list" ? "row" : "card"} scrolls out from under the pill`, async ({ page }) => {
    await withSnapshot(page, MANY);
    await page.goto("/");
    await expect(focused(page)).toBeVisible();
    if (view === "board") await page.getByRole("button", { name: "Board", exact: true }).click();
    const last =
      view === "list"
        ? row(page, 40)
        : page.locator('.board-card[data-key="kuxyy/pard#40"]');
    const clear = () =>
      expect
        .poll(async () => {
          const [item, pill] = await Promise.all([last.boundingBox(), bar(page).boundingBox()]);
          return item && pill ? pill.y - (item.y + item.height) : -1;
        })
        .toBeGreaterThanOrEqual(0);

    // Down to the end by keyboard with a selection: the focused one stays above the pill.
    await page.keyboard.press("x");
    for (let i = 0; i < 39; i++) await page.keyboard.press("j");
    await expect(last).toHaveClass(/active/);
    await clear();
    await snap(page, `test-results/bulk-pill-${view}.png`);

    // Selecting on the last one, already at the bottom, moves it out from under the new pill.
    await page.keyboard.press("Escape");
    await expect(bar(page)).toHaveCount(0);
    await page.keyboard.press("x");
    await clear();
  });
}

/** Checks #1 and #2 and rests on the first until its hint is open. Returns the resting spot. */
async function openHint(page: Page, mocks: Record<string, unknown> = {}) {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await expect(focused(page)).toBeVisible();
  for (const [command, value] of Object.entries(mocks)) await answer(page, command, value);
  await page.keyboard.press("x");
  await page.keyboard.press("Shift+J");
  return restOn(page, row(page, 1));
}

async function restOn(page: Page, target: Locator) {
  const at = await spot(target, 200);
  await page.mouse.move(at.x, at.y);
  await expect(hint(page)).toBeVisible();
  await settled(hint(page));
  return at;
}

async function boxOf(target: Locator) {
  const box = await target.boundingBox();
  if (box === null) throw new Error("no box");
  return box;
}

/** Moves the pointer over `target` in small steps, as a hand would. */
async function glideTo(page: Page, target: Locator, dx?: number) {
  const to = await spot(target, dx);
  await page.mouse.move(to.x, to.y, { steps: 12 });
}

const written = (role: "Status" | "Priority", optionId: string) =>
  ["I_1", "I_2"].map((issueId) => ({
    cmd: "set_issue_field",
    args: { issueId, projectId: "PVT_roadmap", role, optionId },
  }));

test("the pointer can move into the hint and it stays; moving away closes it", async ({ page }) => {
  await page.clock.install();
  await openHint(page);
  // Over the gap and then its own rows, the second checked one under it included.
  await glideTo(page, hintLines(page).last());
  await expect(hint(page)).toBeVisible();
  // Resting inside it, past the delay, opens no second one for the row beneath.
  await page.clock.runFor(PAST_TOOLTIP_DELAY_MS);
  await expect(hint(page)).toHaveCount(1);
  // Straight out to the side, along the line with no menu.
  const [box, line] = await Promise.all([boxOf(hint(page)), boxOf(hintLines(page).last())]);
  await page.mouse.move(box.x + box.width + 60, line.y + line.height / 2, { steps: 4 });
  await expect(hint(page)).toHaveCount(0);

  // With a line's menu open, away from both closes both.
  await restOn(page, row(page, 1));
  await page.keyboard.press("s");
  const beside = await boxOf(menu(page));
  await page.mouse.move(beside.x + beside.width / 2, beside.y + beside.height / 2, { steps: 4 });
  await expect(menu(page)).toBeVisible();
  await page.mouse.move(beside.x + beside.width + 60, beside.y, { steps: 4 });
  await expect(hint(page)).toHaveCount(0);
  await expect(menu(page)).toHaveCount(0);
  await expect(issues(page)).toBeFocused();
});

test("hovering Status opens its options beside the hint; picking one writes every checked issue", async ({ page }) => {
  await openHint(page, { set_issue_field: true });
  await glideTo(page, hintLine(page, "Status"));
  await expect(menu(page)).toHaveAttribute("aria-label", "Set status of 2 issues");
  await expect(hintLine(page, "Status")).toHaveAttribute("aria-expanded", "true");

  // Beside the hint, level with its line.
  const [beside, parent, line] = await Promise.all([
    boxOf(menu(page)),
    boxOf(hint(page)),
    boxOf(hintLine(page, "Status")),
  ]);
  expect(Math.abs(beside.x - (parent.x + parent.width))).toBeLessThanOrEqual(1);
  expect(beside.y).toBeLessThan(line.y);
  expect(beside.y + beside.height).toBeGreaterThan(line.y + line.height);
  await snap(page, "test-results/bulk-hint-status-list.png");

  // A line with no menu takes it away again, and another line brings its own.
  await glideTo(page, hintLines(page).last());
  await expect(menu(page)).toHaveCount(0);
  await expect(issues(page)).toBeFocused();
  await glideTo(page, hintLine(page, "Status"));
  // In a straight line, over the Priority line on the way: the status options stay.
  await glideTo(page, menu(page).getByRole("option", { name: "Done" }));
  await expect(menu(page)).toHaveAttribute("aria-label", "Set status of 2 issues");
  await menu(page).getByRole("option", { name: "Done" }).click();

  await expect(menu(page)).toHaveCount(0);
  await expect(hint(page)).toHaveCount(0);
  await expect(issues(page)).toBeFocused();
  await expect.poll(() => calls(page, "set_issue_field")).toEqual(written("Status", "PVT_roadmap_status_3"));
});

test("P in the open hint opens the priorities there; Esc leaves them, then the hint", async ({ page }) => {
  await openHint(page, { set_issue_field: true });
  await page.keyboard.press("p");
  await expect(menu(page)).toHaveAttribute("aria-label", "Set priority of 2 issues");
  await expect(hintLine(page, "Priority")).toHaveAttribute("aria-expanded", "true");
  await expect(menu(page).getByRole("combobox", { name: "Find a priority" })).toBeFocused();
  const [beside, parent] = await Promise.all([boxOf(menu(page)), boxOf(hint(page))]);
  expect(Math.abs(beside.x - (parent.x + parent.width))).toBeLessThanOrEqual(1);

  await page.keyboard.press("Escape");
  await expect(menu(page)).toHaveCount(0);
  await expect(hint(page)).toBeVisible();
  await expect(issues(page)).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(hint(page)).toHaveCount(0);
  // Neither Esc reached the list.
  await expect(pillCount(page)).toHaveText("2 selected");

  // Search, arrows and Enter are the menu's own.
  await page.mouse.move(0, 0);
  await restOn(page, row(page, 1));
  await page.keyboard.press("p");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowUp");
  await page.keyboard.type("p0");
  await expect(menuOptions(page)).toHaveText(["P0"]);
  await page.keyboard.press("Enter");
  await expect(hint(page)).toHaveCount(0);
  await expect.poll(() => calls(page, "set_issue_field")).toEqual(written("Priority", "PVT_roadmap_priority_0"));
});

test("Shift+C and a click on Close in the hint close every checked issue at once", async ({ page }) => {
  await openHint(page, { set_issue_state: true });
  const closed = (state: "Closed" | "Open") =>
    ["I_1", "I_2"].map((issueId) => ({ cmd: "set_issue_state", args: { issueId, issueState: state } }));
  await page.keyboard.press("Shift+C");
  await expect(hint(page)).toHaveCount(0);
  await expect.poll(() => calls(page, "set_issue_state")).toEqual(closed("Closed"));

  await page.mouse.move(0, 0);
  await restOn(page, row(page, 1));
  await glideTo(page, hintLine(page, "Reopen"));
  await expect(menu(page)).toHaveCount(0);
  await hintLine(page, "Reopen").click();
  await expect(hint(page)).toHaveCount(0);
  await expect.poll(async () => (await calls(page, "set_issue_state")).slice(2)).toEqual(closed("Open"));
});

test("near the right edge a line's menu opens on the hint's left, inside the window", async ({ page }) => {
  await openHint(page);
  await page.mouse.move(0, 0);
  const { width } = await boxOf(row(page, 1));
  const edge = await spot(row(page, 1), width - 2);
  await page.mouse.move(edge.x, edge.y);
  await expect(hint(page)).toBeVisible();
  await settled(hint(page));
  await page.keyboard.press("s");
  const [beside, parent] = await Promise.all([boxOf(menu(page)), boxOf(hint(page))]);
  expect(Math.abs(beside.x + beside.width - parent.x)).toBeLessThanOrEqual(1);
});

test("a card's hint opens the labels beside it and applies one to every checked issue", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await expect(focused(page)).toBeVisible();
  await answer(page, "repo_issue_options", [
    {
      repo: "kuxyy/pard",
      labels: [
        { name: "bug", color: "d73a4a" },
        { name: "docs", color: "0075ca" },
      ],
      assignees: [{ login: "alex", avatar_url: "" }],
    },
  ]);
  await answer(page, "change_issue_labels", true);
  await answer(page, "change_issue_assignees", true);
  await page.keyboard.press("g");
  await page.keyboard.press("b");
  const board = page.getByRole("listbox", { name: "Issues board" });
  const card = (n: number) => board.locator(`[data-key="kuxyy/pard#${n}"]`);
  await expect(card(1)).toBeVisible();
  await page.keyboard.press("x");
  await page.keyboard.press("Shift+J");
  const rest = async () => {
    await page.mouse.move(0, 0);
    await hoverBody(card(1));
    await expect(hint(page)).toBeVisible();
    await settled(hint(page));
  };

  await rest();
  await glideTo(page, hintLine(page, "Labels"));
  await expect(menu(page)).toHaveAttribute("aria-label", "Change labels for 2 issues");
  await expect(menu(page).getByRole("option", { name: "bug", exact: true })).toBeVisible();
  await snap(page, "test-results/bulk-hint-labels-board.png");
  await menu(page).getByRole("option", { name: "bug", exact: true }).click();
  await expect(hint(page)).toHaveCount(0);
  await expect(board).toBeFocused();
  await expect.poll(async () => (await calls(page, "change_issue_labels")).map((c) => c.args)).toEqual([
    { issueIds: ["I_1", "I_2"], add: ["bug"], remove: [] },
  ]);

  await rest();
  await page.keyboard.press("a");
  await expect(menu(page)).toHaveAttribute("aria-label", "Change assignees for 2 issues");
  await menu(page).getByRole("option", { name: "alex" }).click();
  await expect.poll(async () => (await calls(page, "change_issue_assignees")).map((c) => c.args)).toEqual([
    { issueIds: ["I_1", "I_2"], add: ["alex"], remove: [] },
  ]);
});
