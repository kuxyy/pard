import { expect, test, type Page } from "@playwright/test";
import { calls, EMPTY_SNAPSHOT, issueView, itemView, mockIpc, projectView, snap } from "./tauri-mock.ts";
import { expectOptions, pickOption } from "./select.ts";

// The Project as the scope of navigation (ADR-0011 decision 9): the sidebar lists the chosen
// Projects, and each shows its items plus every issue of its linked repositories.

const APP = projectView("PVT_app", "App", {
  status: [
    ["Todo", "Todo"],
    ["Done", "Done"],
  ],
  repositories: ["kuxyy/pard", "kuxyy/site"],
});
const INFRA = projectView("PVT_infra", "Infra", {
  status: [["Queued", "Todo"]],
  repositories: ["acme/infra"],
});

const issueIn = (number: number, repo: string, title: string) => ({ ...issueView(number, title), repo });

const SNAPSHOT = {
  ...EMPTY_SNAPSHOT,
  issues: [
    { ...issueView(1, "Fix the sync loop"), blocked_by: ["I_3"] },
    { ...issueView(2, "Old closed task"), state: "Closed" },
    issueIn(3, "acme/infra", "Rotate the runners"),
    issueIn(4, "kuxyy/site", "Publish the site"),
    issueIn(5, "acme/stray", "Borrowed from elsewhere"),
    issueIn(6, "acme/stray", "In no Project"),
  ],
  project_items: [
    itemView(1, "PVT_app", { Status: "Todo" }),
    itemView(3, "PVT_infra", { Status: "Queued" }),
    itemView(5, "PVT_app", { Status: "Done" }),
  ],
  projects: [APP, INFRA],
};

async function start(page: Page) {
  await mockIpc(page, {
    app_info: { name: "pard", header: "less noise. more progress.", version: "0.1.0" },
    auth_state: true,
    sources: {
      repos: ["kuxyy/pard"],
      projects: [
        { id: APP.id, title: APP.title },
        { id: INFRA.id, title: INFRA.title },
      ],
    },
    available_sources: { repos: [], projects: [] },
    snapshot: SNAPSHOT,
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
}

const sidebar = (page: Page) => page.locator(".sidebar");
const entry = (page: Page, name: string) => sidebar(page).getByRole("button", { name, exact: true });
const current = (page: Page) => sidebar(page).locator('[aria-current="page"]');
const title = (page: Page) => page.getByRole("heading", { level: 1 });
const list = (page: Page) => page.getByRole("listbox", { name: "Issues" });
const board = (page: Page) => page.getByRole("listbox", { name: "Issues board" });
/** The keys of the rows (or cards) shown, sorted. */
const shown = (page: Page, rows: string) =>
  page.locator(rows).evaluateAll((all) => all.map((row) => row.getAttribute("data-key") ?? "").sort());

const APP_KEYS = ["acme/stray#5", "kuxyy/pard#1", "kuxyy/pard#2", "kuxyy/site#4"];
const ALL_KEYS = [...APP_KEYS, "acme/infra#3", "acme/stray#6"].sort();

test("the sidebar lists the Projects, and clicking one scopes the list and the board", async ({ page }) => {
  await start(page);
  await expect(sidebar(page).getByRole("navigation", { name: "Projects" }).getByRole("button")).toHaveText([
    "App",
    "Infra",
  ]);
  // The app starts in the first chosen Project: its items and its repositories' issues.
  await expect(current(page)).toHaveText("App");
  await expect(title(page)).toHaveText("App");
  await expect.poll(() => shown(page, ".issue-row")).toEqual(APP_KEYS);
  await expect(page.getByRole("combobox", { name: "Filter by project" })).toHaveCount(0);
  // Every row is in the open Project: no row repeats its name.
  await expect(page.locator(".issue-row .row-project")).toHaveCount(0);
  await snap(page, "test-results/scope-project-list.png");
  await snap(page, "test-results/scope-sidebar.png");

  await entry(page, "Infra").click();
  await expect(current(page)).toHaveText("Infra");
  await expect(title(page)).toHaveText("Infra");
  await expect.poll(() => shown(page, ".issue-row")).toEqual(["acme/infra#3"]);
  await expect(list(page)).toBeFocused();

  // The board stays on when the scope changes, and G L keeps the scope.
  await page.keyboard.press("g");
  await page.keyboard.press("b");
  await expect.poll(() => shown(page, ".board-card")).toEqual(["acme/infra#3"]);
  await entry(page, "App").click();
  await expect(board(page)).toBeVisible();
  await expect.poll(() => shown(page, ".board-card")).toEqual(APP_KEYS);
  await expect(page.locator(".board-col", { hasText: "Queued" })).toHaveCount(0);
  await page.keyboard.press("g");
  await page.keyboard.press("l");
  await expect(list(page)).toBeVisible();
  await expect(current(page)).toHaveText("App");
});

test("All issues shows everything, and switching scope drops the filters and the selection", async ({ page }) => {
  await start(page);
  await page.getByRole("searchbox", { name: "Filter by title" }).fill("sync");
  await list(page).focus();
  await page.keyboard.press("x");
  await expect(page.locator(".selection-count")).toHaveText("1 selected");

  await entry(page, "All issues").click();
  await expect(current(page)).toHaveText("All issues");
  await expect(title(page)).toHaveText("All issues");
  await expect.poll(() => shown(page, ".issue-row")).toEqual(ALL_KEYS);
  await expect(page.getByRole("searchbox", { name: "Filter by title" })).toHaveValue("");
  await expect(page.locator(".selection-count")).toHaveCount(0);
  await expect(page.getByRole("combobox", { name: "Filter by project" })).toBeVisible();
  await expect(page.getByRole("combobox", { name: "Filter by repository" })).toHaveCount(0);
  // Across Projects, a row names its Project again.
  await expect(page.locator(".issue-row .row-project").first()).toBeVisible();
});

test("a Project of several repositories filters by repository", async ({ page }) => {
  await start(page);
  const filter = page.getByRole("combobox", { name: "Filter by repository" });
  await expectOptions(filter, ["All repositories", "kuxyy/pard", "kuxyy/site"]);
  await pickOption(filter, "kuxyy/site");
  await expect.poll(() => shown(page, ".issue-row")).toEqual(["kuxyy/site#4"]);
  // A Project of one repository has no such filter.
  await entry(page, "Infra").click();
  await expect(filter).toHaveCount(0);
});

test("S on an issue of a linked repository with no item says it is not in the Project yet", async ({ page }) => {
  await start(page);
  await list(page).locator('[data-key="kuxyy/site#4"]').click();
  await page.keyboard.press("s");
  await expect(page.locator(".field-note")).toHaveText(
    "kuxyy/site#4 is not in this Project yet, so it has no status to set.",
  );
  expect(await calls(page, "set_issue_field")).toHaveLength(0);
});

test("the palette opens a Project and All issues", async ({ page }) => {
  await start(page);
  const run = async (command: string) => {
    await page.keyboard.press("Control+k");
    await page.getByRole("combobox", { name: "Search commands" }).fill(command);
    await page.keyboard.press("Enter");
  };
  await run("Open Project: Infra");
  await expect(current(page)).toHaveText("Infra");
  await expect.poll(() => shown(page, ".issue-row")).toEqual(["acme/infra#3"]);
  await run("Open All issues");
  await expect(current(page)).toHaveText("All issues");
  await expect.poll(() => shown(page, ".issue-row")).toEqual(ALL_KEYS);
});

test("a linked issue outside the Project opens in the Project that shows it", async ({ page }) => {
  await start(page);
  await list(page).locator('[data-key="kuxyy/pard#1"]').dblclick();
  await page.getByRole("button", { name: /Rotate the runners/ }).click();
  await expect(page.getByRole("region", { name: "Issue acme/infra#3" })).toBeVisible();
  await expect(current(page)).toHaveText("Infra");
});

test("C inside a Project starts on its repository", async ({ page }) => {
  await start(page);
  await entry(page, "Infra").click();
  await expect(list(page)).toBeFocused();
  await page.keyboard.press("c");
  const form = page.getByRole("dialog", { name: "New issue" });
  await expect(form.getByRole("combobox", { name: "Repository" })).toHaveAttribute("data-value", "acme/infra");
});
