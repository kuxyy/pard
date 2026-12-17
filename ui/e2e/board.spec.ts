import { expect, test, type Page } from "@playwright/test";
import {
  answer,
  AVATAR,
  calls,
  EMPTY_SNAPSHOT,
  emit,
  failure,
  manySnapshot,
  mockIpc,
  PARD_PLANNING,
  planningView,
  plannedView,
  snap,
  openAllIssues,
} from "./tauri-mock.ts";

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

function withWorkspace(
  page: Page,
  snapshot: unknown,
  repos: string[] = ["kuxyy/pard"],
  extra: Record<string, unknown> = {},
) {
  return mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos, projects: [] },
    available_sources: { repos: [], projects: [] },
    set_sources: null,
    sign_out: null,
    snapshot,
    fetch: EMPTY_SNAPSHOT,
    ...extra,
  });
}

const TODO = ["Todo", "Planned"] as const;
const DOING = ["In progress", "Started"] as const;

const BOARD_SMALL = {
  ...EMPTY_SNAPSHOT,
  issues: [
    plannedView(1, "Fix the sync loop", { status: [...TODO], priority: "P0" }, {
      labels: [{ name: "bug", color: "d73a4a" }],
      assignees: [{ login: "octocat", avatar_url: AVATAR }],
      updated_at: "2026-12-09T12:00:00Z",
    }),
    plannedView(2, "Write board shortcuts", { status: [...TODO], priority: "P1" }, {
      labels: [{ name: "ui", color: "0075ca" }],
      updated_at: "2026-12-08T12:00:00Z",
    }),
    plannedView(3, "Polish empty states", { status: [...DOING], priority: "P2" }, { updated_at: "2026-12-07T12:00:00Z" }),
    plannedView(4, "Untriaged orphan", {}, { updated_at: "2026-12-06T12:00:00Z" }),
    { ...plannedView(5, "Old closed task", {}), state: "Closed", updated_at: "2026-12-05T12:00:00Z" },
  ],
  planning: [PARD_PLANNING],
};

const board = (page: Page) => page.getByRole("listbox", { name: "Issues board" });
const boardCard = (page: Page, key: string) => board(page).locator(`.board-card[data-key="${key}"]`);
const boardCol = (page: Page, name: string) => board(page).locator(`.board-col[data-column="${name}"]`);
const activeCard = (page: Page) => board(page).locator(".board-card.active");
const planningCalls = async (page: Page) => (await calls(page, "set_issue_planning")).map((c) => c.args);

async function openBoard(page: Page, snapshot: unknown = BOARD_SMALL, extra: Record<string, unknown> = {}) {
  await withWorkspace(page, snapshot, ["kuxyy/pard"], extra);
  await page.goto("/");
  await page.getByRole("button", { name: "Board", exact: true }).click();
  await expect(board(page)).toBeVisible();
}

test("List/Board switch preserves filters, focus, and selection across views", async ({ page }) => {
  await withWorkspace(page, BOARD_SMALL);
  await page.goto("/");

  const listBtn = page.getByRole("button", { name: "List", exact: true });
  const boardBtn = page.getByRole("button", { name: "Board", exact: true });
  await expect(listBtn).toHaveAttribute("aria-pressed", "true");
  await expect(boardBtn).toHaveAttribute("aria-pressed", "false");

  await page.keyboard.press("x");
  await page.keyboard.press("j");
  await page.keyboard.press("x");
  await expect(page.getByText("2 selected")).toBeVisible();

  await boardBtn.click();
  await expect(board(page)).toBeVisible();
  // A column per status the repository offers, empty ones too; the two without a status of their own.
  expect(await board(page).locator(".board-col").evaluateAll((cols) => cols.map((c) => c.getAttribute("data-column")))).toEqual([
    "Backlog",
    "Todo",
    "In progress",
    "Done",
    "Not planned",
    "No status",
    "Closed",
  ]);
  await expect(activeCard(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
  await expect(page.getByText("2 selected")).toBeVisible();
  await expect(boardCard(page, "kuxyy/pard#1")).toHaveAttribute("data-checked", "true");
  await expect(boardCard(page, "kuxyy/pard#2")).toHaveAttribute("data-checked", "true");
  await snap(page, "test-results/board-default.png");

  const search = page.getByRole("searchbox", { name: "Filter by title" });
  await search.fill("nonexistent");
  await expect(board(page)).toContainText("No issues match the filters.");
  await search.fill("");

  await listBtn.click();
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeVisible();
});

test("a board only shows No status and Closed when an issue needs them, and Duplicate only when one has it", async ({ page }) => {
  await openBoard(page, {
    ...EMPTY_SNAPSHOT,
    issues: [plannedView(1, "Planned", { status: [...TODO] })],
    planning: [PARD_PLANNING],
  });
  expect(await board(page).locator(".board-col").evaluateAll((cols) => cols.map((c) => c.getAttribute("data-column")))).toEqual([
    "Backlog",
    "Todo",
    "In progress",
    "Done",
    "Not planned",
  ]);
  await page.getByRole("button", { name: "List", exact: true }).click();
  await page.reload();
});

test("board keyboard navigation, S menu and the direct move shortcuts close and reopen at once", async ({ page }) => {
  await openBoard(page);
  await expect(activeCard(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await expect(activeCard(page).locator(".label-dot")).toHaveCSS("background-color", "rgb(215, 58, 74)");

  await page.keyboard.press("ArrowDown");
  await expect(activeCard(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
  await page.keyboard.press("ArrowRight");
  await expect(activeCard(page)).toHaveAttribute("data-key", "kuxyy/pard#3");
  await page.keyboard.press("ArrowLeft");
  await expect(activeCard(page)).toHaveAttribute("data-key", "kuxyy/pard#1");

  // `]` moves #1 from Todo to In progress at once, and keeps the focus on it.
  await page.keyboard.press("]");
  await expect(boardCol(page, "In progress").locator('[data-key="kuxyy/pard#1"]')).toBeVisible();
  await expect(activeCard(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await expect(boardCard(page, "kuxyy/pard#1").locator(".write-mark.sending")).toBeVisible();
  expect(await planningCalls(page)).toEqual([{ issueIds: ["I_1"], change: { kind: "Status", name: "In progress" } }]);

  // `]` again closes it: Done is a completed status, shown before GitHub answers.
  await page.keyboard.press("]");
  await expect(boardCol(page, "Done").locator('[data-key="kuxyy/pard#1"]')).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(page.locator(".issue-detail .state-badge")).toHaveText("Closed");
  await page.keyboard.press("Escape");
  // `]` on to Not planned also closes; `[` back to In progress reopens at once.
  await page.keyboard.press("]");
  await expect(boardCol(page, "Not planned").locator('[data-key="kuxyy/pard#1"]')).toBeVisible();
  await page.keyboard.press("[");
  await page.keyboard.press("[");
  await expect(boardCol(page, "In progress").locator('[data-key="kuxyy/pard#1"]')).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(page.locator(".issue-detail .state-badge")).toHaveText("Open");
  await page.keyboard.press("Escape");
  expect((await planningCalls(page)).map((c) => (c as { change: { name: string } }).change.name)).toEqual([
    "In progress",
    "Done",
    "Not planned",
    "Done",
    "In progress",
  ]);

  // `S` opens the status menu on the board and moves #1 to Done.
  await page.keyboard.press("s");
  await expect(page.locator(".field-menu")).toBeVisible();
  await page.keyboard.type("done");
  await page.keyboard.press("Enter");
  await expect(boardCol(page, "Done").locator('[data-key="kuxyy/pard#1"]')).toBeVisible();
  await expect(activeCard(page)).toHaveAttribute("data-key", "kuxyy/pard#1");

  await page.keyboard.press("Enter");
  await expect(page.locator(".issue-detail")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(board(page)).toBeVisible();
  await expect(activeCard(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
});

test("a drop on Done closes, settles on changed, and a drop on a status reopens a closed issue", async ({ page }) => {
  await openBoard(page);
  await boardCard(page, "kuxyy/pard#1").dragTo(boardCol(page, "Done"));
  await expect(boardCol(page, "Done").locator('[data-key="kuxyy/pard#1"]')).toBeVisible();
  await expect(activeCard(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await expect(boardCard(page, "kuxyy/pard#1").locator(".write-mark.sending")).toBeVisible();
  expect(await planningCalls(page)).toEqual([{ issueIds: ["I_1"], change: { kind: "Status", name: "Done" } }]);

  // Engine confirms: the pending write mark goes.
  await answer(page, "fetch", {
    ...EMPTY_SNAPSHOT,
    issues: [plannedView(1, "Fix the sync loop", { status: ["Done", "Completed"], priority: "P0" })],
  });
  await emit(page, "changed", { entity: "Issues", ids: ["I_1"] });
  await expect(boardCard(page, "kuxyy/pard#1").locator(".write-mark")).toHaveCount(0);

  // A closed issue dropped on an open status reopens, with no question.
  await boardCard(page, "kuxyy/pard#1").dragTo(boardCol(page, "Backlog"));
  await expect(boardCol(page, "Backlog").locator('[data-key="kuxyy/pard#1"]')).toBeVisible();
  expect((await planningCalls(page)).at(-1)).toEqual({ issueIds: ["I_1"], change: { kind: "Status", name: "Backlog" } });
});

test("No status, Closed and Duplicate take no drop and say why", async ({ page }) => {
  // Wide enough for every column, so each is a drop target in view.
  await page.setViewportSize({ width: 2800, height: 800 });
  await openBoard(page, {
    ...BOARD_SMALL,
    issues: [
      ...BOARD_SMALL.issues,
      plannedView(6, "A twin", { status: ["Duplicate", "Duplicate"] }),
    ],
    planning: [planningView("kuxyy/pard", {
      statuses: [["Backlog", "Backlog"], ["Todo", "Planned"], ["In progress", "Started"], ["Done", "Completed"], ["Duplicate", "Duplicate"]],
    })],
  });
  const note = page.locator(".field-note");
  await boardCard(page, "kuxyy/pard#2").dragTo(boardCol(page, "No status"));
  await expect(note).toContainText("A status cannot be cleared. Drop the issue on the status it should have.");
  await expect(boardCol(page, "Todo").locator('[data-key="kuxyy/pard#2"]')).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(note).toHaveCount(0);
  await boardCard(page, "kuxyy/pard#3").dragTo(boardCol(page, "Closed"));
  await expect(note).toContainText("Closed has no status of its own. Drop the issue on Done or Not planned.");
  await page.keyboard.press("Escape");
  await expect(note).toHaveCount(0);
  await boardCard(page, "kuxyy/pard#1").dragTo(boardCol(page, "Duplicate"));
  await expect(note).toContainText("Duplicate needs the other issue: set it on GitHub.");
  await expect(boardCol(page, "Todo").locator('[data-key="kuxyy/pard#1"]')).toBeVisible();
  expect(await calls(page, "set_issue_planning")).toEqual([]);
});

test("a mixed selection dropped on a status is one set_issue_planning call", async ({ page }) => {
  await openBoard(page);
  await page.keyboard.press("x");
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("x");
  await boardCard(page, "kuxyy/pard#3").dragTo(boardCol(page, "Backlog"));
  await expect.poll(() => planningCalls(page)).toEqual([
    { issueIds: ["I_1", "I_3"], change: { kind: "Status", name: "Backlog" } },
  ]);
});

test("a move the engine refuses puts the card back and says why", async ({ page }) => {
  await openBoard(page, BOARD_SMALL, {
    set_issue_planning: failure("rate limit exceeded"),
    // A rejected enqueue leaves the original issue in the engine's cache.
    fetch: { ...EMPTY_SNAPSHOT, issues: [BOARD_SMALL.issues[0]] },
  });
  await boardCard(page, "kuxyy/pard#1").dragTo(boardCol(page, "Done"));
  await expect(page.locator(".field-note")).toContainText("rate limit exceeded");
  expect((await calls(page, "fetch")).at(-1)?.args).toEqual({ entity: "Issues", ids: ["I_1"] });
  await expect(boardCol(page, "Todo").locator('[data-key="kuxyy/pard#1"]')).toBeVisible();
});

test("two repositories offering different statuses give the columns of both, in GitHub's order", async ({ page }) => {
  await page.setViewportSize({ width: 2800, height: 800 });
  await withWorkspace(
    page,
    {
      ...EMPTY_SNAPSHOT,
      issues: [
        plannedView(1, "Pard one", { status: [...TODO] }),
        { ...plannedView(9, "Web one", { status: ["Review", "Started"] }), node_id: "I_w9", repo: "acme/web" },
      ],
      planning: [
        PARD_PLANNING,
        planningView("acme/web", { statuses: [["Backlog", "Backlog"], ["Review", "Started"], ["Shipped", "Completed"]] }),
      ],
    },
    ["kuxyy/pard", "acme/web"],
  );
  await page.goto("/");
  await openAllIssues(page);
  await page.getByRole("button", { name: "Board", exact: true }).click();
  expect(await board(page).locator(".board-col").evaluateAll((cols) => cols.map((c) => c.getAttribute("data-column")))).toEqual([
    "Backlog",
    "Todo",
    "In progress",
    "Done",
    "Not planned",
    "Review",
    "Shipped",
  ]);
  // Dropping a card on a column its repository lacks says so instead of moving it.
  await boardCard(page, "kuxyy/pard#1").dragTo(boardCol(page, "Review"));
  await expect(page.getByText("Cannot move to Review: no repository of the selection offers it.")).toBeVisible();
  expect(await calls(page, "set_issue_planning")).toEqual([]);
});

test("board virtualizes 2,000 issues so only visible cards stay in the DOM", async ({ page }) => {
  await withWorkspace(page, manySnapshot(2000));
  await page.goto("/");
  await expect(page.getByText("2000", { exact: true })).toBeVisible();

  await page.getByRole("button", { name: "Board", exact: true }).click();
  await expect(board(page)).toBeVisible();
  await expect(boardCol(page, "Todo").locator(".board-card").first()).toBeVisible();
  const domCards = await board(page).locator(".board-card").count();
  expect(domCards).toBeGreaterThan(0);
  expect(domCards).toBeLessThan(100);
});

test("the filter bar fits the minimum window and four columns fit the default window", async ({ page }) => {
  await withWorkspace(page, BOARD_SMALL);
  await page.setViewportSize({ width: 720, height: 480 });
  await page.goto("/");
  await openAllIssues(page);
  await expect(page.getByRole("combobox", { name: "Filter by label" })).toBeVisible();
  const bar = page.locator(".filters");
  expect(await bar.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
  expect(await bar.locator(".filter-text").evaluate((node) => node.clientWidth)).toBeGreaterThan(130);
  await page.keyboard.type("gb");
  await expect(board(page)).toBeVisible();
  await page.setViewportSize({ width: 1200, height: 800 });
  expect(await board(page).evaluate((node) => {
    const fourth = node.querySelectorAll(".board-col")[3];
    return fourth && fourth.getBoundingClientRect().right <= node.getBoundingClientRect().right + 1;
  })).toBe(true);
});

test("board commands move cards and focus a named filter without leaking keys", async ({ page }) => {
  await openBoard(page);
  await expect(activeCard(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  const command = async (name: string) => {
    await page.keyboard.press("Control+k");
    const query = page.getByRole("combobox", { name: "Search commands" });
    await query.fill(name);
    await query.press("Enter");
  };
  await command("move right");
  await expect(boardCol(page, "In progress").locator('[data-key="kuxyy/pard#1"]')).toBeVisible();
  await command("filter by priority");
  await expect(page.getByRole("combobox", { name: "Filter by priority" })).toBeFocused();
});
