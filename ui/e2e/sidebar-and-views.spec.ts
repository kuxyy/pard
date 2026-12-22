import { expect, test, type Page } from "@playwright/test";
import {
  calls,
  EMPTY_SNAPSHOT,
  inboxView,
  mockIpc,
  pardProjectView,
  PARD_PLANNING,
  plannedView,
  savedViewView,
  snap,
} from "./tauri-mock.ts";
import { pickOption, chooseView, viewButton } from "./select.ts";

// Redesigned project-focused sidebar, collapsible/customizable Workspace, and Saved Views.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

const BACKEND = pardProjectView("pp_backend", "Backend", ["acme/api"], "Rocket");
const WEB = pardProjectView("pp_web", "Web", ["acme/web"], "Globe");

const ISSUES = [
  plannedView(1, "Fix auth timeout", { status: ["In progress", "Started"], priority: "P0" }, {
    repo: "acme/api",
    labels: [{ name: "bug", color: "d73a4a" }],
  }),
  plannedView(2, "Add metrics endpoint", { status: ["Todo", "Planned"], priority: "P2" }, {
    repo: "acme/api",
  }),
  plannedView(3, "Polish sidebar spacing", { status: ["Todo", "Planned"], priority: "P1" }, {
    repo: "acme/web",
    labels: [{ name: "ui", color: "0075ca" }],
  }),
];

const URGENT_BUGS = savedViewView("sv_urgent", "Urgent bugs", {
  project_id: "pp_backend",
  pinned: true,
  layout: "List",
  filters: { label: "bug", priority: "P0" },
});

const UNPINNED_VIEW = savedViewView("sv_backlog", "Backlog ideas", {
  project_id: "pp_backend",
  pinned: false,
  layout: "Board",
  filters: { status: "Todo" },
});

async function start(page: Page, views = [URGENT_BUGS, UNPINNED_VIEW], extra: Record<string, unknown> = {}) {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["acme/api", "acme/web"] },
    available_sources: { repos: [] },
    snapshot: {
      ...EMPTY_SNAPSHOT,
      issues: ISSUES,
      planning: [
        { ...PARD_PLANNING, repo: "acme/api" },
        { ...PARD_PLANNING, repo: "acme/web" },
      ],
      pard_projects: [BACKEND, WEB],
      saved_views: views,
      inbox: [inboxView("101", "Check PR #42", "2026-12-09T10:00:00Z")],
    },
    fetch: { ...EMPTY_SNAPSHOT, saved_views: views },
    ...extra,
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
}

const sidebar = (page: Page) => page.locator(".sidebar");
const title = (page: Page) => page.getByRole("heading", { level: 1 });

test("minimal sidebar: brand menu holds utilities, Workspace collapses and More toggles secondary modules", async ({ page }) => {
  await start(page);

  // Secondary modules start tucked into More, and utilities live inside the pard brand menu.
  await expect(sidebar(page).getByRole("button", { name: "Actions" })).toHaveCount(0);
  await expect(sidebar(page).getByRole("button", { name: "Releases" })).toHaveCount(0);
  await expect(sidebar(page).getByRole("button", { name: "Sign out" })).toHaveCount(0);
  await expect(sidebar(page).getByRole("button", { name: "Appearance" })).toHaveCount(0);

  // Brand menu exposes Sync now, Sources, Appearance and Sign out.
  await sidebar(page).getByRole("button", { name: "pard menu" }).click();
  const brandMenu = sidebar(page).getByRole("menu", { name: "App menu" });
  await expect(brandMenu).toBeVisible();
  await expect(brandMenu.getByRole("menuitem", { name: /Sync now/ })).toBeVisible();
  await expect(brandMenu.getByRole("menuitem", { name: /Sources/ })).toBeVisible();
  await expect(brandMenu.getByRole("menuitem", { name: "Appearance" })).toBeVisible();
  await expect(brandMenu.getByRole("menuitem", { name: "Sign out" })).toBeVisible();
  await brandMenu.getByRole("menuitem", { name: /Sources/ }).click();
  await expect(title(page)).toHaveText("Sources");

  // Expanding More reveals Actions and Releases and persists sidebar preferences.
  await sidebar(page).locator('[data-entry="workspace-more"]').click();
  await expect(sidebar(page).getByRole("button", { name: "Actions" })).toBeVisible();
  await expect(sidebar(page).getByRole("button", { name: "Releases" })).toBeVisible();
  await expect.poll(async () => (await calls(page, "set_sidebar_preferences")).length).toBeGreaterThanOrEqual(1);

  // Customize workspace moves Actions out of More into the main Workspace list.
  await sidebar(page).getByRole("button", { name: "Customize workspace" }).click();
  const customize = sidebar(page).getByRole("menu", { name: "Workspace modules" });
  await expect(customize).toBeVisible();
  await customize.getByRole("menuitemcheckbox", { name: "Actions" }).click();
  await page.keyboard.press("Escape");

  // Collapse More: Actions stays visible in Workspace while Releases stays inside More.
  await sidebar(page).locator('[data-entry="workspace-more"]').click();
  await expect(sidebar(page).getByRole("button", { name: "Actions" })).toBeVisible();
  await expect(sidebar(page).getByRole("button", { name: "Releases" })).toHaveCount(0);

  // Collapsing Workspace hides Workspace items while keeping Inbox and Projects visible.
  await sidebar(page).getByRole("button", { name: "Workspace", exact: true }).click();
  await expect(sidebar(page).locator('[data-entry="views"]')).toHaveCount(0);
  await expect(sidebar(page).getByRole("button", { name: /Inbox/ })).toBeVisible();
  await expect(sidebar(page).locator('[data-project="pp_backend"]')).toBeVisible();
});

test("projects expand to show Issues and pinned views directly inside the project", async ({ page }) => {
  await start(page);

  // No separate Favorites section exists in the sidebar.
  await expect(sidebar(page).getByText("Favorites")).toHaveCount(0);

  const backendGroup = sidebar(page).getByRole("group", { name: "Backend" });
  await expect(backendGroup).toBeVisible();
  await expect(backendGroup.locator('[data-entry="project:pp_backend"]')).toHaveText("Issues");
  await expect(backendGroup.locator('[data-entry="view:sv_urgent"]')).toHaveText("Urgent bugs");
  // Unpinned view does NOT appear in the sidebar.
  await expect(backendGroup.locator('[data-entry="view:sv_backlog"]')).toHaveCount(0);

  // Clicking the pinned view opens its project with its filters applied.
  await backendGroup.locator('[data-entry="view:sv_urgent"]').click();
  await expect(title(page)).toHaveText("Urgent bugs");
  await expect(page.locator(".app-title-context")).toHaveText("Backend");
  await expect(backendGroup.locator('[data-entry="view:sv_urgent"]')).toHaveAttribute("aria-current", "page");
  await expect(page.locator(".issue-row")).toHaveCount(1);
  await expect(page.locator(".issue-row").first()).toContainText("Fix auth timeout");

  // Collapsing Backend hides its children and marks the collapsed project row as current.
  await sidebar(page).locator('[data-project="pp_backend"]').click();
  await expect(backendGroup).toHaveCount(0);
  await expect(sidebar(page).locator('[data-project="pp_backend"]')).toHaveAttribute("aria-current", "page");

  // Re-expanding restores Issues and pinned views.
  await sidebar(page).locator('[data-project="pp_backend"]').click();
  await expect(backendGroup.locator('[data-entry="view:sv_urgent"]')).toBeVisible();
});

test("Views screen pins a view into its project in the sidebar, and Save view creates a new pinned view", async ({ page }) => {
  await start(page);

  // Open Views screen via sidebar.
  await sidebar(page).locator('[data-entry="views"]').click();
  await expect(title(page)).toHaveText("Views");
  await expect(page.getByRole("option", { name: /Backlog ideas/ })).toBeVisible();

  // Pinning "Backlog ideas" puts it inside Backend in the sidebar immediately.
  const backlogRow = page.getByRole("option", { name: /Backlog ideas/ });
  await backlogRow.getByRole("button", { name: "Pin inside Backend" }).click();
  await expect.poll(async () => (await calls(page, "set_saved_view_pinned")).length).toBe(1);
  const backendGroup = sidebar(page).getByRole("group", { name: "Backend" });
  await expect(backendGroup.locator('[data-entry="view:sv_backlog"]')).toHaveText("Backlog ideas");

  // Unpinning from sidebar context menu removes it from the project tree.
  await backendGroup.locator('[data-entry="view:sv_backlog"]').click({ button: "right" });
  await page.getByRole("menuitem", { name: "Unpin from sidebar" }).click();
  await expect(backendGroup.locator('[data-entry="view:sv_backlog"]')).toHaveCount(0);

  // Filter Web issues and save directly as a new pinned view.
  await sidebar(page).locator('[data-entry="project:pp_web"]').click();
  await expect(title(page)).toHaveText("Web");
  await page.getByRole("button", { name: "Filter", exact: true }).click();
  await pickOption(page.getByRole("combobox", { name: "Filter by label" }), "ui");
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Create view" }).click();

  const dialog = page.getByRole("dialog", { name: "New view" });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByText("Pin inside Web in sidebar")).toBeVisible();
  await dialog.getByRole("textbox", { name: "Name" }).fill("UI polish");
  await dialog.getByRole("button", { name: "Create view" }).click();

  await expect(dialog).toHaveCount(0);
  await expect.poll(async () => (await calls(page, "save_saved_view")).length).toBe(1);
  await expect(sidebar(page).getByRole("group", { name: "Web" }).getByRole("button", { name: "UI polish" })).toBeVisible();
  await expect(title(page)).toHaveText("UI polish");
});

test("the filters sit behind one icon, each one on is a chip that takes it off", async ({ page }) => {
  await start(page, []);
  const filters = page.locator(".issue-list .filters");
  // No row of menus: only the title search and the filter icon.
  await expect(filters.getByRole("combobox")).toHaveCount(0);
  const button = filters.getByRole("button", { name: "Filter", exact: true });
  await button.click();
  const panel = page.getByRole("group", { name: "Filters" });
  await expect(panel.getByRole("combobox", { name: "Filter by status" })).toBeFocused();
  await pickOption(panel.getByRole("combobox", { name: "Filter by label" }), "bug");
  await pickOption(panel.getByRole("combobox", { name: "Filter by priority" }), "P0");
  await page.keyboard.press("Escape");
  await expect(filters.getByRole("button", { name: "Filter, 2 on" })).toBeFocused();
  await expect(filters.locator(".filter-chip")).toHaveText(["Label: bug", "Priority: P0"]);
  await expect(page.locator(".issue-row")).toHaveCount(1);

  await filters.getByRole("button", { name: "Remove filter Priority: P0" }).click();
  await expect(filters.locator(".filter-chip")).toHaveText(["Label: bug"]);
  await filters.getByRole("button", { name: "Filter, 1 on" }).click();
  await panel.getByRole("button", { name: "Clear filters" }).click();
  await expect(filters.locator(".filter-chip")).toHaveCount(0);
  await expect(filters.getByRole("button", { name: "Filter", exact: true })).toBeVisible();
});

test("Create view in a project's issues takes the project, the view and the filters, and the icon picked", async ({ page }) => {
  await start(page, []);
  await sidebar(page).locator('[data-entry="project:pp_backend"]').click();
  await expect(title(page)).toHaveText("Backend");
  await chooseView(page, "Timeline");
  await page.getByRole("button", { name: "Filter", exact: true }).click();
  await pickOption(page.getByRole("combobox", { name: "Filter by label" }), "bug");
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Create view" }).click();

  const dialog = page.getByRole("dialog", { name: "New view" });
  await expect(dialog.getByRole("combobox", { name: "View project" })).toHaveText("Backend");
  await expect(dialog.getByRole("combobox", { name: "View layout" })).toHaveText("Timeline");
  await expect(dialog.getByText("Label: bug")).toBeVisible();
  await dialog.getByRole("textbox", { name: "Name" }).fill("Bug dates");

  // Any Keyline icon, found by name.
  await dialog.getByRole("button", { name: "View icon: Layers" }).click();
  await page.keyboard.type("calendar check");
  const picked = dialog.getByRole("listbox", { name: "Icons" }).getByRole("option").first();
  await expect(picked).toHaveAccessibleName("Calendar check");
  await page.keyboard.press("Enter");
  await expect(dialog.getByRole("button", { name: "View icon: Calendar check" })).toBeFocused();
  await dialog.getByRole("button", { name: "Create view" }).click();

  await expect.poll(async () => (await calls(page, "save_saved_view")).map((c) => c.args)).toEqual([
    {
      draft: {
        id: null,
        name: "Bug dates",
        icon: "calendar-check",
        color: null,
        project_id: "pp_backend",
        pinned: true,
        layout: "Timeline",
        filters: { text: "", status: null, label: "bug", priority: null, milestone: null, repo: null },
      },
    },
  ]);
  // It opens in its own view, inside its project.
  await expect(title(page)).toHaveText("Bug dates");
  await expect(viewButton(page)).toHaveAccessibleName("View: Timeline");
  await expect(sidebar(page).getByRole("group", { name: "Backend" }).getByRole("button", { name: "Bug dates" })).toBeVisible();
});

test("the way an open view is shown is part of it: switching it offers Update view, which saves the new layout", async ({ page }) => {
  await start(page);
  await sidebar(page).locator('[data-entry="view:sv_urgent"]').click();
  await expect(title(page)).toHaveText("Urgent bugs");
  await expect(viewButton(page)).toHaveAccessibleName("View: List");
  await expect(page.getByRole("button", { name: "Update view" })).toHaveCount(0);
  await chooseView(page, "Split");
  await page.getByRole("button", { name: "Update view" }).click();
  await expect.poll(async () => (await calls(page, "save_saved_view")).map((c) => (c.args as { draft: { id: string; layout: string } }).draft)).toEqual([
    expect.objectContaining({ id: "sv_urgent", layout: "Split" }),
  ]);
  await expect(page.getByRole("button", { name: "Update view" })).toHaveCount(0);
});

test.describe("review screenshots", () => {
  test.use({ deviceScaleFactor: 2 });
  for (const theme of ["Pard Dark", "Pard Light"]) {
    const slug = theme === "Pard Dark" ? "dark" : "light";
    test(`sidebar, pinned view and Views screen in ${theme}`, async ({ page }) => {
      const uiPolish = savedViewView("sv_ui", "UI polish", {
        project_id: "pp_web",
        pinned: true,
        layout: "List",
        filters: { label: "ui" },
      });
      await start(page, [URGENT_BUGS, UNPINNED_VIEW, uiPolish], {
        appearance: { theme, ui_font: null, mono_font: null, themes: [] },
      });
      await page.mouse.move(1150, 750);
      await page.evaluate(() => document.fonts.ready);
      await snap(page, `test-results/better-sidebar-${slug}.png`);

      await sidebar(page).locator('[data-entry="view:sv_urgent"]').click();
      await expect(page.locator(".app-title-context")).toHaveText("Backend");
      await page.mouse.move(1150, 750);
      await snap(page, `test-results/better-sidebar-pinned-view-${slug}.png`);

      await sidebar(page).locator('[data-entry="views"]').click();
      await expect(page.getByRole("region", { name: "Views", exact: true })).toBeVisible();
      await page.mouse.move(1150, 750);
      await snap(page, `test-results/better-sidebar-views-${slug}.png`);

      if (slug === "dark") {
        await sidebar(page).locator('[data-entry="workspace-more"]').click();
        await sidebar(page).getByRole("button", { name: "pard menu" }).click();
        await expect(sidebar(page).getByRole("menu", { name: "App menu" })).toBeVisible();
        await snap(page, "test-results/better-sidebar-menus-dark.png");
      }
    });
  }
});
