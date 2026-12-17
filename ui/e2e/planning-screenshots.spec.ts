import { expect, test, type Page } from "@playwright/test";
import {
  AVATAR,
  EMPTY_SNAPSHOT,
  milestoneView,
  mockIpc,
  PARD_PLANNING,
  plannedView,
} from "./tauri-mock.ts";
import { THEMES } from "./themes.ts";
import { pickOption } from "./select.ts";

// The review pictures of the planning screens, only with E2E_SCREENSHOTS=1 (`npm run e2e`):
// list, board, detail with a menu open and the new-issue form with everything picked, in a dark
// and a light theme, at a pixel ratio of 2. They land in test-results/planning/.

test.skip(process.env.E2E_SCREENSHOTS !== "1", "review pictures: set E2E_SCREENSHOTS=1");
test.use({ deviceScaleFactor: 2, contextOptions: { reducedMotion: "reduce" } });

const SNAPSHOT = {
  ...EMPTY_SNAPSHOT,
  issues: [
    plannedView(1, "Bots: one owner for the staging push", { status: ["In progress", "Started"], priority: "P0", effort: "M", milestone: [1, "v1"] }, {
      body: "The sync loop **stalls** after a rate limit.",
      labels: [{ name: "bug", color: "d73a4a" }, { name: "engine", color: "0e8a16" }],
      assignees: [{ login: "octocat", avatar_url: AVATAR }],
      updated_at: "2026-12-09T12:00:00Z",
    }),
    plannedView(2, "Write the list docs", { status: ["Todo", "Planned"], priority: "P2", milestone: [2, "v2"] }, { labels: [{ name: "docs", color: "0075ca" }], updated_at: "2026-12-08T12:00:00Z" }),
    plannedView(3, "Sync status bar", { status: ["Todo", "Planned"], priority: "P1" }, { updated_at: "2026-12-07T12:00:00Z" }),
    plannedView(4, "Polish empty states", { status: ["Backlog", "Backlog"] }, { updated_at: "2026-12-06T12:00:00Z" }),
    plannedView(5, "Shipped the board", { status: ["Done", "Completed"], priority: "P3" }, { updated_at: "2026-12-05T12:00:00Z" }),
    plannedView(6, "Untriaged", {}, { updated_at: "2026-12-04T12:00:00Z" }),
  ],
  planning: [PARD_PLANNING],
  milestones: [milestoneView("kuxyy/pard", 1, "v1", "2026-12-10"), milestoneView("kuxyy/pard", 2, "v2", "2999-03-01"), milestoneView("kuxyy/pard", 3, "Someday")],
};

async function start(page: Page, themeName: string, snapshot: Record<string, unknown> = SNAPSHOT) {
  await mockIpc(page, {
    app_info: { name: "pard", header: "less noise. more progress.", version: "0.1.0" },
    auth_state: true,
    appearance: { theme: themeName, ui_font: null, mono_font: null, themes: [] },
    sources: { repos: ["kuxyy/pard"], projects: [] },
    available_sources: { repos: [], projects: [] },
    snapshot,
    fetch: EMPTY_SNAPSHOT,
    repo_issue_options: [{ repo: "kuxyy/pard", labels: [{ name: "bug", color: "d73a4a" }], assignees: [] }],
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
}

for (const kind of ["dark", "light"] as const) {
  const theme = THEMES.find((t) => t.kind === kind);
  if (theme === undefined) throw new Error(`a ${kind} theme`);
  const out = (name: string) => `test-results/planning/${name}-${kind}.png`;

  test.describe(`in ${theme.name}`, () => {
    test("list, and the list at 800 px", async ({ page }) => {
      await start(page, theme.name);
      await page.screenshot({ path: out("list") });
      await page.setViewportSize({ width: 800, height: 700 });
      await page.screenshot({ path: out("list-800") });
    });

    test("board", async ({ page }) => {
      await start(page, theme.name);
      await page.getByRole("button", { name: "Board", exact: true }).click();
      await expect(page.getByRole("listbox", { name: "Issues board" })).toBeVisible();
      await page.screenshot({ path: out("board") });
    });

    test("detail with the milestone menu open", async ({ page }) => {
      await start(page, theme.name);
      await page.keyboard.press("Enter");
      await expect(page.locator(".issue-detail")).toBeVisible();
      await page.keyboard.press("m");
      await expect(page.locator(".field-menu")).toBeVisible();
      await page.screenshot({ path: out("detail-menu") });
    });

    test("new issue with everything picked", async ({ page }) => {
      await start(page, theme.name);
      await page.keyboard.press("c");
      const form = page.getByRole("dialog", { name: "New issue" });
      await page.keyboard.type("Crash on start");
      await pickOption(form.getByRole("combobox", { name: "Status" }), "In progress");
      await pickOption(form.getByRole("combobox", { name: "Priority" }), "P0");
      await pickOption(form.getByRole("combobox", { name: "Estimate" }), "M");
      await pickOption(form.getByRole("combobox", { name: "Milestone" }), "v1");
      await pickOption(form.getByRole("combobox", { name: "Add label" }), "bug");
      await page.screenshot({ path: out("new-issue") });
    });
  });
}
