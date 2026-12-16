import { expect, test, type Page } from "@playwright/test";
import {
  answer,
  calls,
  EMPTY_SNAPSHOT,
  failure,
  githubView,
  issueView,
  itemView,
  mockIpc,
  projectView,
  snap,
} from "./tauri-mock.ts";

// A Project's tabs (ADR-0011 decision 9): Overview (the readme), Issues and its GitHub views.

const README = "## What it is\n\nA **keyboard-first** client.\n\n- fast\n- offline";

const project = (readme: string | null) =>
  projectView("PVT_app", "App", {
    status: [
      ["Todo", "Todo"],
      ["Done", "Done"],
    ],
    readme,
    shortDescription: "The desktop client.",
    views: [
      githubView(1, "Kanban", "Board"),
      githubView(2, "Bugs", "Table", "label:bug is:open reviewer:octocat", [{ field: "Title", descending: false }]),
    ],
  });

const SNAPSHOT = {
  ...EMPTY_SNAPSHOT,
  issues: [
    { ...issueView(1, "Fix the sync loop"), labels: [{ name: "bug", color: "d73a4a" }] },
    issueView(2, "Write the guide"),
    { ...issueView(3, "Old crash"), state: "Closed", labels: [{ name: "bug", color: "d73a4a" }] },
  ],
  project_items: [itemView(1, "PVT_app", { Status: "Todo" }), itemView(2, "PVT_app", { Status: "Todo" })],
  projects: [project(README)],
};

async function start(page: Page, readme: string | null = README) {
  await mockIpc(page, {
    app_info: { name: "pard", header: "less noise. more progress.", version: "0.1.0" },
    auth_state: true,
    sources: { repos: ["kuxyy/pard"], projects: [{ id: "PVT_app", title: "App" }] },
    available_sources: { repos: [], projects: [] },
    snapshot: { ...SNAPSHOT, projects: [project(readme)] },
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
}

const tab = (page: Page, name: string) => page.getByRole("tab", { name, exact: true });
const rows = (page: Page) => page.locator(".issue-row");

test("the tab row lists Overview, Issues and the views; the arrows move and G I returns", async ({ page }) => {
  await start(page);
  await expect(page.getByRole("tablist", { name: "Project views" }).getByRole("tab")).toHaveText([
    "Overview",
    "Issues",
    "Kanban",
    "Bugs",
  ]);
  await expect(tab(page, "Issues")).toHaveAttribute("aria-selected", "true");

  await tab(page, "Issues").focus();
  await page.keyboard.press("ArrowRight");
  await expect(tab(page, "Kanban")).toBeFocused();
  await expect(page.getByRole("listbox", { name: "Issues board" })).toBeVisible();
  // The focus stays in the tab row, also from a board to a list and to the Overview.
  await page.keyboard.press("ArrowRight");
  await expect(tab(page, "Bugs")).toBeFocused();
  await page.keyboard.press("Home");
  await expect(tab(page, "Overview")).toBeFocused();
  await expect(page.getByRole("region", { name: "Overview" })).toBeVisible();
  await page.keyboard.press("ArrowRight");
  await expect(tab(page, "Issues")).toBeFocused();
  await expect(rows(page)).toHaveCount(3);

  await page.keyboard.press("End");
  await page.keyboard.press("g");
  await page.keyboard.press("i");
  await expect(tab(page, "Issues")).toHaveAttribute("aria-selected", "true");
});

test("the Overview renders the readme and edits it", async ({ page }) => {
  await start(page);
  await tab(page, "Overview").click();
  const overview = page.getByRole("region", { name: "Overview" });
  await expect(overview.getByRole("heading", { name: "What it is" })).toBeVisible();
  await expect(overview.getByText("The desktop client.")).toBeVisible();
  await expect(overview.getByRole("list", { name: "Linked repositories" })).toContainText("kuxyy/pard");
  await snap(page, "test-results/project-overview.png");

  await overview.getByRole("button", { name: "Open on GitHub" }).click();
  expect(await calls(page, "open_on_github")).toHaveLength(1);

  // Esc with nothing typed leaves the editor and sends nothing.
  await page.keyboard.press("e");
  const readme = page.getByRole("textbox", { name: "Readme" });
  await expect(readme).toBeFocused();
  await expect(readme).toHaveValue(README);
  await page.keyboard.press("Escape");
  await expect(readme).toHaveCount(0);
  expect(await calls(page, "set_project_readme")).toHaveLength(0);

  await overview.getByRole("button", { name: "Edit" }).click();
  await readme.fill("## Now\n\nShipping the tabs.");
  await page.keyboard.press("Control+Enter");
  await expect(overview.getByRole("heading", { name: "Now" })).toBeVisible();
  expect((await calls(page, "set_project_readme")).map((c) => c.args)).toEqual([
    { projectId: "PVT_app", readme: "## Now\n\nShipping the tabs." },
  ]);
});

test("a refused readme shows GitHub's reason", async ({ page }) => {
  await start(page);
  await answer(page, "set_project_readme", failure("Resource not accessible by integration"));
  await answer(page, "fetch", { ...EMPTY_SNAPSHOT, projects: [project(README)] });
  await tab(page, "Overview").click();
  await page.keyboard.press("e");
  await page.getByRole("textbox", { name: "Readme" }).fill("Refused");
  await page.keyboard.press("Control+Enter");
  await expect(page.getByText("Resource not accessible by integration")).toBeVisible();
  await expect(page.getByRole("heading", { name: "What it is" })).toBeVisible();
});

test("an empty readme says so, and C still creates from the Overview", async ({ page }) => {
  await start(page, null);
  await tab(page, "Overview").click();
  await expect(page.getByText("This Project has no overview yet. Press E to write its readme.")).toBeVisible();
  await page.keyboard.press("c");
  await expect(page.getByRole("dialog")).toBeVisible();
});

test("a table view filters the list and says what it does not apply", async ({ page }) => {
  await start(page);
  await tab(page, "Bugs").click();
  await expect(rows(page)).toHaveCount(1);
  await expect(rows(page)).toContainText("Fix the sync loop");
  await expect(page.getByRole("note")).toHaveText("pard does not apply: reviewer:octocat, sort by Title");
  await expect(page.getByRole("group", { name: "View" })).toHaveCount(0);
  await snap(page, "test-results/project-view.png");

  // The user's own filter still narrows the view.
  await page.keyboard.press("/");
  await page.keyboard.type("guide");
  await expect(rows(page)).toHaveCount(0);
  await expect(page.getByText("No issues match the filters.")).toBeVisible();
});

test("a board view shows the board", async ({ page }) => {
  await start(page);
  await tab(page, "Kanban").click();
  await expect(page.getByRole("listbox", { name: "Issues board" })).toBeVisible();
  await expect(page.getByRole("note")).toHaveCount(0);
});
