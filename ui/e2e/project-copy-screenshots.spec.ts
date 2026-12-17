import { expect, test, type Page } from "@playwright/test";
import { EMPTY_SNAPSHOT, issueView, mockIpc, planningView } from "./tauri-mock.ts";
import { THEMES } from "./themes.ts";
import { pickOption } from "./select.ts";

// The review pictures of the dialog that copies planning from a GitHub Project, only with
// E2E_SCREENSHOTS=1: the permission, the code, the preview with statuses to point, what stays out
// open and done, in a dark and a light theme, at a pixel ratio of 2. They land in
// test-results/copy/.

test.skip(process.env.E2E_SCREENSHOTS !== "1", "review pictures: set E2E_SCREENSHOTS=1");
test.use({ deviceScaleFactor: 2, contextOptions: { reducedMotion: "reduce" } });

const ROADMAP = { id: "PVT_1", title: "Roadmap", owner: "acme", url: "https://github.com/orgs/acme/projects/1" };
const PLAN = {
  project_id: "PVT_1",
  project_title: "Roadmap",
  items: 120,
  used: { status: "Stage", priority: "Priority", milestone: "Sprint", estimate: "Size" },
  status: 38,
  priority: 21,
  effort: 9,
  milestone: 0,
  issues_changed: 42,
  left_out: [
    { reason: { kind: "status_unmatched", option_id: "O_blocked", option: "Blocked" }, count: 6 },
    { reason: { kind: "status_unmatched", option_id: "O_review", option: "In review" }, count: 3 },
    { reason: { kind: "not_chosen", repo: "acme/docs" }, count: 14 },
    { reason: { kind: "issue_closed" }, count: 9 },
    { reason: { kind: "already_planned", field: "Status" }, count: 7 },
    { reason: { kind: "would_close", option: "Done" }, count: 5 },
    { reason: { kind: "no_milestone", title: "v3", repo: "acme/api" }, count: 4 },
    { reason: { kind: "no_priority_field", owner: "kuxyy" }, count: 2 },
    { reason: { kind: "number_estimate" }, count: 11 },
    { reason: { kind: "not_an_issue" }, count: 8 },
  ],
};

async function start(page: Page, themeName: string, answers: Record<string, unknown> = {}) {
  await mockIpc(page, {
    app_info: { name: "pard", header: "less noise. more progress.", version: "0.1.0" },
    auth_state: true,
    appearance: { theme: themeName, ui_font: null, mono_font: null, themes: [] },
    sources: { repos: ["acme/api"], projects: [] },
    available_sources: { repos: [], projects: [] },
    snapshot: {
      ...EMPTY_SNAPSHOT,
      issues: [issueView(1)],
      planning: [planningView("acme/api", { statuses: [["Backlog", "Backlog"], ["Todo", "Planned"], ["In progress", "Started"], ["In review", "Started"], ["Done", "Completed"]] })],
    },
    fetch: EMPTY_SNAPSHOT,
    copyable_projects: { needs_permission: false, projects: [ROADMAP] },
    preview_planning_copy: PLAN,
    copy_planning: 42,
    allow_project_access: { user_code: "ABCD-1234", verification_uri: "https://github.com/login/device", copied: true },
    cancel_project_access: null,
    ...answers,
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
  await page.keyboard.press("Control+k");
  await page.getByRole("dialog", { name: "Command palette" }).getByRole("combobox").fill("copy from a github");
  await page.keyboard.press("Enter");
}

for (const kind of ["dark", "light"] as const) {
  const theme = THEMES.find((t) => t.kind === kind);
  if (theme === undefined) throw new Error(`a ${kind} theme`);
  const out = (name: string) => `test-results/copy/${name}-${kind}.png`;
  const dialog = (page: Page) => page.getByRole("dialog", { name: "Copy from a GitHub Project" });

  test.describe(`in ${theme.name}`, () => {
    test("permission, then the code", async ({ page }) => {
      await start(page, theme.name, { copyable_projects: { needs_permission: true, projects: [] } });
      await expect(dialog(page).getByRole("button", { name: "Allow on GitHub" })).toBeFocused();
      await dialog(page).screenshot({ path: out("permission") });
      await dialog(page).getByRole("button", { name: "Allow on GitHub" }).click();
      await expect(dialog(page).getByLabel("Your code")).toBeVisible();
      await dialog(page).screenshot({ path: out("code") });
    });

    test("the preview with statuses to point, and what stays out open", async ({ page }) => {
      await start(page, theme.name);
      await expect(dialog(page).getByRole("button", { name: "Copy to 42 issues" })).toBeVisible();
      await dialog(page).screenshot({ path: out("preview") });
      await pickOption(dialog(page).getByRole("combobox", { name: "Where “Blocked” goes" }), "In progress");
      await dialog(page).locator(".project-copy-out summary").click();
      await dialog(page).screenshot({ path: out("stays-out") });
    });

    test("done", async ({ page }) => {
      await start(page, theme.name);
      await dialog(page).getByRole("button", { name: "Copy to 42 issues" }).click();
      await expect(dialog(page).getByText(/^Copying to 42 issues/)).toBeVisible();
      await dialog(page).screenshot({ path: out("done") });
    });
  });
}
