import { expect, test, type Page } from "@playwright/test";
import {
  answer,
  AVATAR,
  calls,
  EMPTY_SNAPSHOT,
  emit,
  failure,
  issueView,
  itemView,
  manySnapshot,
  mockIpc,
  projectView,
  ROADMAP,
  snap,
  openAllIssues,
} from "./tauri-mock.ts";
import { pickOption } from "./select.ts";

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

const INFRA = projectView("PVT_infra", "Infra", {
  status: [
    ["Queued", "Todo"],
    ["Shipped", "Done"],
  ],
  priority: [
    ["High", "High"],
    ["Low", "Low"],
  ],
  repositories: ["acme/elsewhere"],
});

function withWorkspace(
  page: Page,
  snapshot: unknown,
  projects: { id: string; title: string }[] = [{ id: "PVT_roadmap", title: "Roadmap" }],
  repos: string[] = ["kuxyy/pard"],
  extra: Record<string, unknown> = {},
) {
  return mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos, projects },
    available_sources: { repos: [], projects: [] },
    set_sources: null,
    sign_out: null,
    snapshot,
    fetch: EMPTY_SNAPSHOT,
    ...extra,
  });
}

const BOARD_SMALL = {
  issues: [
    {
      ...issueView(1, "Fix the sync loop"),
      labels: [{ name: "bug", color: "d73a4a" }],
      assignees: [{ login: "octocat", avatar_url: AVATAR }],
      updated_at: "2026-12-09T12:00:00Z",
    },
    {
      ...issueView(2, "Write board shortcuts"),
      labels: [{ name: "ui", color: "0075ca" }],
      updated_at: "2026-12-08T12:00:00Z",
    },
    {
      ...issueView(3, "Polish empty states"),
      updated_at: "2026-12-07T12:00:00Z",
    },
    {
      ...issueView(4, "Untriaged orphan"),
      updated_at: "2026-12-06T12:00:00Z",
    },
    {
      ...issueView(5, "Old closed task"),
      state: "Closed",
      updated_at: "2026-12-05T12:00:00Z",
    },
  ],
  project_items: [
    itemView(1, "PVT_roadmap", { Status: "Todo", Priority: "P0" }),
    itemView(2, "PVT_roadmap", { Status: "Todo", Priority: "P1" }),
    itemView(3, "PVT_roadmap", { Status: "In progress", Priority: "P2" }),
  ],
  projects: [ROADMAP],
};

const CROSS_PROJECT = {
  issues: [
    { ...issueView(1, "Shared platform issue"), updated_at: "2026-12-09T12:00:00Z" },
    {
      ...issueView(9, "Provision build cache"),
      node_id: "I_other_9",
      repo: "acme/elsewhere",
      updated_at: "2026-12-08T12:00:00Z",
    },
    { ...issueView(3, "Roadmap only task"), updated_at: "2026-12-07T12:00:00Z" },
    { ...issueView(4, "No project task"), updated_at: "2026-12-06T12:00:00Z" },
  ],
  project_items: [
    itemView(1, "PVT_roadmap", { Status: "In progress", Priority: "P0" }),
    itemView(1, "PVT_infra", { Status: "Shipped", Priority: "Low" }),
    { ...itemView(9, "PVT_infra", { Status: "Queued", Priority: "High" }), content_id: "I_other_9" },
    itemView(3, "PVT_roadmap", { Status: "Todo", Priority: "P1" }),
  ],
  projects: [ROADMAP, INFRA],
};

const board = (page: Page) => page.getByRole("listbox", { name: "Issues board" });
const boardCard = (page: Page, key: string) => board(page).locator(`.board-card[data-key="${key}"]`);
const boardCol = (page: Page, name: string) => board(page).locator(`.board-col[data-column="${name}"]`);
const activeCard = (page: Page) => board(page).locator(".board-card.active");

test("List/Board switch preserves filters, focus, and selection across views", async ({ page }) => {
  await withWorkspace(page, BOARD_SMALL);
  await page.goto("/");

  const listBtn = page.getByRole("button", { name: "List", exact: true });
  const boardBtn = page.getByRole("button", { name: "Board", exact: true });
  await expect(listBtn).toHaveAttribute("aria-pressed", "true");
  await expect(boardBtn).toHaveAttribute("aria-pressed", "false");

  // Select #1 and #2 in List view, move focus to #2.
  await page.keyboard.press("x");
  await page.keyboard.press("j");
  await page.keyboard.press("x");
  await expect(page.getByText("2 selected")).toBeVisible();

  // Switch to Board view: focus, selection, and empty Project columns are present.
  await boardBtn.click();
  await expect(boardBtn).toHaveAttribute("aria-pressed", "true");
  await expect(board(page)).toBeVisible();
  await expect(boardCol(page, "Backlog")).toBeVisible();
  await expect(boardCol(page, "Todo")).toBeVisible();
  await expect(boardCol(page, "In progress")).toBeVisible();
  await expect(boardCol(page, "Done")).toBeVisible();
  await expect(activeCard(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
  await expect(page.getByText("2 selected")).toBeVisible();
  await expect(boardCard(page, "kuxyy/pard#1")).toHaveAttribute("data-checked", "true");
  await expect(boardCard(page, "kuxyy/pard#2")).toHaveAttribute("data-checked", "true");
  await snap(page, "test-results/board-default.png");

  // Shared filters work on the board and show EmptyState when nothing matches.
  const search = page.getByRole("searchbox", { name: "Filter by title" });
  await search.fill("nonexistent");
  await expect(board(page)).toContainText("No issues match the filters.");
  await search.fill("");

  // Switch back to List view: list is visible again.
  await listBtn.click();
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeVisible();
});

test("board keyboard navigation, S menu, and direct move shortcut preserve focus", async ({ page }) => {
  await withWorkspace(page, BOARD_SMALL);
  await page.goto("/");
  await page.getByRole("button", { name: "Board", exact: true }).click();
  await expect(activeCard(page)).toHaveAttribute("data-key", "kuxyy/pard#1");

  await expect(activeCard(page).locator(".label-dot")).toHaveCSS("background-color", "rgb(215, 58, 74)");

  // ArrowDown moves within Todo column; ArrowRight jumps to In progress; ArrowLeft returns.
  await page.keyboard.press("ArrowDown");
  await expect(activeCard(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
  await page.keyboard.press("ArrowRight");
  await expect(activeCard(page)).toHaveAttribute("data-key", "kuxyy/pard#3");
  await page.keyboard.press("ArrowLeft");
  await expect(activeCard(page)).toHaveAttribute("data-key", "kuxyy/pard#1");

  // Direct move shortcut `]` moves #1 from Todo -> In progress optimistically and keeps focus on #1.
  await page.keyboard.press("]");
  await expect(boardCol(page, "In progress").locator('[data-key="kuxyy/pard#1"]')).toBeVisible();
  await expect(activeCard(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await expect(boardCard(page, "kuxyy/pard#1").locator(".write-mark.sending")).toBeVisible();
  expect(await calls(page, "set_issue_field")).toEqual([
    {
      cmd: "set_issue_field",
      args: { issueId: "I_1", projectId: "PVT_roadmap", role: "Status", optionId: "PVT_roadmap_status_2" },
    },
  ]);

  // `S` opens the status field menu on the board and moves #1 to Done.
  await page.keyboard.press("s");
  const menu = page.locator(".field-menu");
  await expect(menu).toBeVisible();
  await page.keyboard.type("done");
  await page.keyboard.press("Enter");
  await expect(boardCol(page, "Done").locator('[data-key="kuxyy/pard#1"]')).toBeVisible();
  await expect(activeCard(page)).toHaveAttribute("data-key", "kuxyy/pard#1");

  // Enter opens detail; Esc returns to board with focus preserved.
  await page.keyboard.press("Enter");
  await expect(page.locator(".issue-detail")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(board(page)).toBeVisible();
  await expect(activeCard(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
});

test("board drag-and-drop queues optimistic write, settles on changed, and guards invalid drops", async ({ page }) => {
  await withWorkspace(page, BOARD_SMALL);
  await page.goto("/");
  await page.getByRole("button", { name: "Board", exact: true }).click();

  // Drag #1 from Todo to empty Done column.
  await boardCard(page, "kuxyy/pard#1").dragTo(boardCol(page, "Done"));
  await expect(boardCol(page, "Done").locator('[data-key="kuxyy/pard#1"]')).toBeVisible();
  await expect(activeCard(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await expect(boardCard(page, "kuxyy/pard#1").locator(".write-mark.sending")).toBeVisible();
  expect(await calls(page, "set_issue_field")).toEqual([
    {
      cmd: "set_issue_field",
      args: { issueId: "I_1", projectId: "PVT_roadmap", role: "Status", optionId: "PVT_roadmap_status_3" },
    },
  ]);

  // Engine confirms: pending write mark disappears.
  await answer(page, "fetch", {
    issues: [],
    project_items: [itemView(1, "PVT_roadmap", { Status: "Done", Priority: "P0" })],
    projects: [],
  });
  await emit(page, "changed", { entity: "ProjectItems", ids: ["PVTI_PVT_roadmap_1"] });
  await expect(boardCard(page, "kuxyy/pard#1").locator(".write-mark")).toHaveCount(0);

  // Invalid drop 1: orphan issue (#4, in no chosen Project) dropped on In progress is guarded.
  await boardCard(page, "kuxyy/pard#4").dragTo(boardCol(page, "In progress"));
  await expect(page.locator(".field-note")).toContainText("is not in this Project yet");
  await expect(boardCol(page, "No status").locator('[data-key="kuxyy/pard#4"]')).toBeVisible();
  expect(await calls(page, "set_issue_field")).toHaveLength(1);

  // Invalid drop 2: dropping #2 onto Closed column is guarded with no IPC call.
  await boardCard(page, "kuxyy/pard#2").dragTo(boardCol(page, "Closed"));
  await expect(page.locator(".field-note")).toContainText("Cannot move issues into Closed");
  await expect(boardCol(page, "Todo").locator('[data-key="kuxyy/pard#2"]')).toBeVisible();
  expect(await calls(page, "set_issue_field")).toHaveLength(1);
});

test("failed board move rolls back the optimistic card position and reports the error", async ({ page }) => {
  await withWorkspace(page, BOARD_SMALL, [{ id: "PVT_roadmap", title: "Roadmap" }], ["kuxyy/pard"], {
    set_issue_field: failure("rate limit exceeded"),
    // A rejected enqueue leaves the original item in the engine's cache.
    fetch: { ...EMPTY_SNAPSHOT, project_items: [BOARD_SMALL.project_items[0]] },
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Board", exact: true }).click();

  await boardCard(page, "kuxyy/pard#1").dragTo(boardCol(page, "Done"));
  await expect(page.locator(".field-note")).toContainText("rate limit exceeded");
  expect((await calls(page, "fetch")).at(-1)?.args).toEqual({
    entity: "ProjectItems", ids: ["PVTI_PVT_roadmap_1"],
  });
  await expect(boardCol(page, "Todo").locator('[data-key="kuxyy/pard#1"]')).toBeVisible();
});

test("cross-project view shows origin, filters by project scope, and single-Project scope edits that Project", async ({
  page,
}) => {
  await withWorkspace(
    page,
    CROSS_PROJECT,
    [
      { id: "PVT_roadmap", title: "Roadmap" },
      { id: "PVT_infra", title: "Infra" },
    ],
    ["kuxyy/pard", "acme/elsewhere"],
  );
  await page.goto("/");
  await openAllIssues(page);

  // All projects: shows issues from both repos and Projects with Project origin pills.
  const list = page.getByRole("listbox", { name: "Issues" });
  await expect(list.locator('[data-key="kuxyy/pard#1"] .origin-project')).toHaveText("Roadmap");
  await expect(list.locator('[data-key="acme/elsewhere#9"] .origin-project')).toHaveText("Infra");
  await expect(list.locator('[data-key="acme/elsewhere#9"]')).toContainText("elsewhere#9");
  await snap(page, "test-results/list-cross-project.png");

  // Project scope filter: No project shows only #4.
  const projectFilter = page.getByRole("combobox", { name: "Filter by project" });
  await pickOption(projectFilter, "No project");
  await expect(list.locator(".issue-row")).toHaveCount(1);
  await expect(list.locator('[data-key="kuxyy/pard#4"]')).toBeVisible();

  // Single-Project scope: Infra shows #1 under Infra's status (Shipped) and #9 under Queued.
  await pickOption(projectFilter, "Infra");
  await expect(list.locator(".issue-row")).toHaveCount(2);
  await expect(list.locator('[data-key="kuxyy/pard#1"]')).toHaveAttribute("aria-description", "Shipped");
  // Project origin pill hides when scoped to a single Project.
  await expect(list.locator(".origin-project")).toHaveCount(0);

  // Switch to Board while scoped to Infra: columns are Infra's (Queued, Shipped) and moving #1 targets PVT_infra!
  await page.getByRole("button", { name: "Board", exact: true }).click();
  await expect(boardCol(page, "Queued")).toBeVisible();
  await expect(boardCol(page, "Shipped")).toBeVisible();
  await expect(boardCol(page, "Backlog")).toHaveCount(0);
  await snap(page, "test-results/board-cross-project.png");

  await boardCard(page, "kuxyy/pard#1").click();
  await page.keyboard.press("[");
  await expect(boardCol(page, "Queued").locator('[data-key="kuxyy/pard#1"]')).toBeVisible();
  expect(await calls(page, "set_issue_field")).toEqual([
    {
      cmd: "set_issue_field",
      args: { issueId: "I_1", projectId: "PVT_infra", role: "Status", optionId: "PVT_infra_status_0" },
    },
  ]);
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

test("a shared issue keeps the chosen Project across list, detail, palette and board", async ({ page }) => {
  await withWorkspace(page, CROSS_PROJECT, [
    { id: "PVT_roadmap", title: "Roadmap" },
    { id: "PVT_infra", title: "Infra" },
  ], ["kuxyy/pard", "acme/elsewhere"]);
  await page.goto("/");
  await openAllIssues(page);
  await pickOption(page.getByRole("combobox", { name: "Filter by project" }), "Infra");
  await page.locator('.issue-row[data-key="kuxyy/pard#1"]').dblclick();
  await expect(page.getByRole("button", { name: "Status: Shipped. Change" })).toBeVisible();
  await page.keyboard.press("Control+k");
  await page.getByRole("combobox", { name: "Search commands" }).fill("change status");
  await page.keyboard.press("Enter");
  await page.getByRole("option", { name: "Queued", exact: true }).click();
  await expect.poll(async () => (await calls(page, "set_issue_field"))[0]?.args).toEqual({
    issueId: "I_1", projectId: "PVT_infra", role: "Status", optionId: "PVT_infra_status_0",
  });
  await page.keyboard.type("gb");
  await expect(boardCol(page, "Queued").locator('[data-key="kuxyy/pard#1"]')).toBeVisible();
  await page.keyboard.type("gi");
  await expect(page.locator('.issue-row[data-key="kuxyy/pard#1"]')).toHaveAttribute("aria-description", /Queued/);
});

test("the filter bar fits the minimum window and four columns fit the default window", async ({ page }) => {
  await withWorkspace(page, CROSS_PROJECT, [
    { id: "PVT_roadmap", title: "Roadmap" },
    { id: "PVT_infra", title: "Infra" },
  ]);
  await page.setViewportSize({ width: 720, height: 480 });
  await page.goto("/");
  await openAllIssues(page);
  await expect(page.getByRole("combobox", { name: "Filter by project" })).toBeVisible();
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
  await withWorkspace(page, BOARD_SMALL);
  await page.goto("/");
  await page.getByRole("button", { name: "Board", exact: true }).click();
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
