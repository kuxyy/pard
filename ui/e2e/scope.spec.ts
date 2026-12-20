import { expect, test, type Page } from "@playwright/test";
import { EMPTY_SNAPSHOT, issueView, mockIpc, pardProjectView, snap } from "./tauri-mock.ts";
import { expectOptions, pickOption, issueFilter } from "./select.ts";

// The pard project as the scope of navigation (ADR-0013): the sidebar lists the projects, and
// each shows the issues its sources hold. What the editor and the sidebar do is in projects.spec.ts.

const APP = pardProjectView("pp_app", "App", ["kuxyy/pard", "kuxyy/site"]);
const INFRA = pardProjectView("pp_infra", "Infra", ["acme/infra"]);

const issueIn = (number: number, repo: string, title: string) => ({ ...issueView(number, title), repo });

const SNAPSHOT = {
  ...EMPTY_SNAPSHOT,
  issues: [
    { ...issueView(1, "Fix the sync loop"), blocked_by: ["I_3"] },
    { ...issueView(2, "Old closed task"), state: "Closed" },
    issueIn(3, "acme/infra", "Rotate the runners"),
    issueIn(4, "kuxyy/site", "Publish the site"),
    issueIn(6, "acme/docs", "In no project"),
  ],
  pard_projects: [APP, INFRA],
};

async function start(page: Page) {
  await mockIpc(page, {
    app_info: { name: "pard", header: "less noise. more progress.", version: "0.1.0" },
    auth_state: true,
    sources: { repos: ["kuxyy/pard", "kuxyy/site", "acme/infra", "acme/docs"] },
    available_sources: { repos: [] },
    snapshot: SNAPSHOT,
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
}

const sidebar = (page: Page) => page.locator(".sidebar");
const entry = (page: Page, name: string) => sidebar(page).getByRole("button", { name: new RegExp(`^${name}( \\d+)?$`) });
const projectIssues = (page: Page, name: string) =>
  sidebar(page).getByRole("group", { name }).getByRole("button", { name: "Issues" });
const current = (page: Page) => sidebar(page).locator('[aria-current="page"]');
const title = (page: Page) => page.getByRole("heading", { level: 1 });
const list = (page: Page) => page.getByRole("listbox", { name: "Issues" });
const board = (page: Page) => page.getByRole("listbox", { name: "Issues board" });
/** The keys of the rows (or cards) shown, sorted. */
const shown = (page: Page, rows: string) =>
  page.locator(rows).evaluateAll((all) => all.map((row) => row.getAttribute("data-key") ?? "").sort());

const APP_KEYS = ["kuxyy/pard#1", "kuxyy/pard#2", "kuxyy/site#4"];
const ALL_KEYS = [...APP_KEYS, "acme/infra#3", "acme/docs#6"].sort();

test("the sidebar lists the projects, and clicking Issues scopes the list and the board", async ({ page }) => {
  await start(page);
  await expect(sidebar(page).getByRole("navigation", { name: "Projects" }).locator("[data-project] .sidebar-label")).toHaveText([
    "App",
    "Infra",
  ]);
  await expect(entry(page, "Not in a project")).toBeVisible();
  // The app starts in the first project.
  await expect(projectIssues(page, "App")).toHaveAttribute("aria-current", "page");
  await expect(title(page)).toHaveText("App");
  await expect.poll(() => shown(page, ".issue-row")).toEqual(APP_KEYS);
  await snap(page, "test-results/scope-project-list.png");

  await projectIssues(page, "Infra").click();
  await expect(projectIssues(page, "Infra")).toHaveAttribute("aria-current", "page");
  await expect(title(page)).toHaveText("Infra");
  await expect.poll(() => shown(page, ".issue-row")).toEqual(["acme/infra#3"]);
  await expect(list(page)).toBeFocused();

  // The board stays on when the scope changes, and G L keeps the scope.
  await page.keyboard.press("g");
  await page.keyboard.press("b");
  await expect.poll(() => shown(page, ".board-card")).toEqual(["acme/infra#3"]);
  await projectIssues(page, "App").click();
  await expect(board(page)).toBeVisible();
  await expect.poll(() => shown(page, ".board-card")).toEqual(APP_KEYS);
  await page.keyboard.press("g");
  await page.keyboard.press("l");
  await expect(list(page)).toBeVisible();
  await expect(projectIssues(page, "App")).toHaveAttribute("aria-current", "page");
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
  // No filter by project anymore: the sidebar is where projects are chosen.
  await expect(page.getByRole("combobox", { name: "Filter by project" })).toHaveCount(0);
  await expect(await issueFilter(page, "Filter by repository")).toBeVisible();
});

test("Not in a project shows the issues no project holds", async ({ page }) => {
  await start(page);
  await entry(page, "Not in a project").click();
  await expect(title(page)).toHaveText("Not in a project");
  await expect.poll(() => shown(page, ".issue-row")).toEqual(["acme/docs#6"]);
});

test("a project of several repositories filters by repository", async ({ page }) => {
  await start(page);
  const filter = await issueFilter(page, "Filter by repository");
  await expectOptions(filter, ["All repositories", "kuxyy/pard", "kuxyy/site"]);
  await pickOption(filter, "kuxyy/site");
  await expect.poll(() => shown(page, ".issue-row")).toEqual(["kuxyy/site#4"]);
  // A project of one repository has no such filter.
  await projectIssues(page, "Infra").click();
  await page.getByRole("button", { name: "Filter", exact: true }).click();
  await expect(page.getByRole("group", { name: "Filters" }).getByRole("combobox", { name: "Filter by label" })).toBeVisible();
  await expect(filter).toHaveCount(0);
});

test("the palette opens a project and All issues", async ({ page }) => {
  await start(page);
  const run = async (command: string) => {
    await page.keyboard.press("Control+k");
    await page.getByRole("combobox", { name: "Search commands" }).fill(command);
    await page.keyboard.press("Enter");
  };
  await run("Go to Infra");
  await expect(projectIssues(page, "Infra")).toHaveAttribute("aria-current", "page");
  await expect.poll(() => shown(page, ".issue-row")).toEqual(["acme/infra#3"]);
  await run("Open All issues");
  await expect(current(page)).toHaveText("All issues");
  await expect.poll(() => shown(page, ".issue-row")).toEqual(ALL_KEYS);
});

test("a linked issue outside the project opens in the project that holds it", async ({ page }) => {
  await start(page);
  await list(page).locator('[data-key="kuxyy/pard#1"]').dblclick();
  await page.getByRole("button", { name: /Rotate the runners/ }).click();
  await expect(page.getByRole("region", { name: "Issue acme/infra#3" })).toBeVisible();
  await expect(projectIssues(page, "Infra")).toHaveAttribute("aria-current", "page");
});

test("C inside a project starts on its repository", async ({ page }) => {
  await start(page);
  await projectIssues(page, "Infra").click();
  await expect(list(page)).toBeFocused();
  await page.keyboard.press("c");
  const form = page.getByRole("dialog", { name: "New issue" });
  await expect(form.getByRole("combobox", { name: "Repository" })).toHaveAttribute("data-value", "acme/infra");
});
