import { expect, test, type Page } from "@playwright/test";
import { answer, calls, emit, EMPTY_SNAPSHOT, failure, issueView, mockIpc, projectView } from "./tauri-mock.ts";

// pard's default Project, created from the sources picker, and a field added to an imported
// Project (ADR-0013 decisions 2, 4 and 8). The engine's chain is tested in Rust; here only the
// step, its keys and focus, and what is shown.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

const AVAILABLE = {
  repos: [
    { full_name: "kuxyy/pard", private: false, archived: false },
    { full_name: "kuxyy/notes", private: true, archived: false },
  ],
  projects: [{ id: "PVT_roadmap", title: "Roadmap", owner: "kuxyy", closed: false }],
};

function signedIn(page: Page, sources: unknown, extra: Record<string, unknown> = {}) {
  return mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources,
    available_sources: AVAILABLE,
    set_sources: null,
    sign_out: null,
    snapshot: EMPTY_SNAPSHOT,
    fetch: EMPTY_SNAPSHOT,
    ...extra,
  });
}

const option = (page: Page, name: string) => page.getByRole("option", { name });
const createBox = (page: Page) => page.getByRole("checkbox", { name: /^Create a Project for/ });

test("checking a repository offers its Project, created by keyboard with an edited title", async ({ page }) => {
  await signedIn(page, { repos: [], projects: [] });
  await page.goto("/");
  const list = page.getByRole("listbox", { name: "Sources" });
  await expect(list).toBeFocused();
  // Nothing checked: nothing to create.
  await expect(page.getByRole("region", { name: "New Project" })).toHaveCount(0);

  await page.keyboard.press("Space"); // kuxyy/pard
  const panel = page.getByRole("region", { name: "New Project" });
  await expect(createBox(page)).toBeChecked();
  await expect(createBox(page)).toHaveAccessibleName("Create a Project for this repository");
  const title = panel.getByRole("textbox", { name: "Project title" });
  await expect(title).toHaveValue("pard");
  // Never read yet: the count would be wrong, so it is left out.
  const addIssues = panel.getByRole("checkbox", { name: "Add the open issues of this repository" });
  await expect(addIssues).toBeChecked();
  await expect(panel).toContainText("With Status, Priority, Cycle and Estimate set up, linked to kuxyy/pard.");
  await page.screenshot({ path: "test-results/sources-new-project.png" });

  // Tab goes from the list to the step; its keys are its own.
  await page.keyboard.press("Tab");
  await expect(createBox(page)).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(title).toBeFocused();
  await page.keyboard.press("Control+A");
  await page.keyboard.type("pard work");
  await expect(title).toHaveValue("pard work");
  await expect(option(page, "kuxyy/pard")).toHaveAttribute("aria-selected", "true");
  await expect(page.getByText("1 chosen")).toBeVisible();
  // Esc gives the keys back to the list.
  await page.keyboard.press("Escape");
  await expect(list).toBeFocused();
  await expect(page.getByRole("heading", { name: "Sources" })).toBeVisible();

  await page.keyboard.press("Enter");
  await expect(page.getByText("Syncing 1 repository and 1 Project.")).toBeVisible();
  expect((await calls(page, "set_sources")).map((c) => c.args)).toEqual([
    { sources: { repos: ["kuxyy/pard"], projects: [] } },
  ]);
  const [created] = await calls(page, "create_project");
  expect(created?.args).toEqual({
    temporaryId: expect.stringMatching(/^new-project-[a-z0-9]+-[a-z0-9]+$/) as unknown,
    title: "pard work",
    repos: ["kuxyy/pard"],
    addOpenIssues: true,
  });
  const hint = page.getByRole("status", { name: "New Project" });
  await expect(hint).toHaveText("Creating the Project “pard work” on GitHub…");
  await page.screenshot({ path: "test-results/main-project-creating.png" });

  // GitHub confirmed it: the optional auto-add hint, with its Workflows page.
  const temporaryId = (created?.args as { temporaryId: string }).temporaryId;
  await emit(page, "project-created", {
    temporary_id: temporaryId,
    node_id: "PVT_new",
    url: "https://github.com/users/kuxyy/projects/12",
  });
  await expect(hint).toContainText("Project “pard work” created. Optional: GitHub can add new issues to it by itself.");
  await page.screenshot({ path: "test-results/main-project-created.png" });
  await hint.getByRole("button", { name: "Turn on auto-add in Workflows ↗" }).click();
  expect((await calls(page, "open_workflows")).map((c) => c.args)).toEqual([
    { url: "https://github.com/users/kuxyy/projects/12/workflows" },
  ]);
  await hint.getByRole("button", { name: "Dismiss" }).click();
  await expect(hint).toHaveCount(0);
  await expect(page.getByText("Syncing 1 repository and 1 Project.")).toBeVisible();

  // The chosen sources name GitHub's id from now on, and nothing is created twice.
  await page.keyboard.press("Control+Comma");
  await expect(createBox(page)).not.toBeChecked();
  await page.getByRole("listbox", { name: "Sources" }).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByText("Syncing 1 repository and 1 Project.")).toBeVisible();
  expect((await calls(page, "set_sources")).map((c) => c.args)).toEqual([
    { sources: { repos: ["kuxyy/pard"], projects: [] } },
    { sources: { repos: ["kuxyy/pard"], projects: [{ id: "PVT_new", title: "pard work" }] } },
  ]);
  expect(await calls(page, "create_project")).toHaveLength(1);
});

test("with every repository read, the open issues are counted; unchecking leaves them out", async ({ page }) => {
  const closed = { ...issueView(3), state: "Closed" };
  await signedIn(
    page,
    { repos: ["kuxyy/pard"], projects: [] },
    { snapshot: { issues: [issueView(1), issueView(2), closed], project_items: [], projects: [] } },
  );
  await page.goto("/");
  await expect(page.getByText("3 issues loaded.")).toBeVisible();
  await page.keyboard.press("Control+Comma");
  const addIssues = page.getByRole("checkbox", { name: "Add the 2 open issues of this repository" });
  await expect(addIssues).toBeChecked();
  await addIssues.uncheck();
  await page.keyboard.press("Enter");
  await expect(page.getByText("Syncing 1 repository and 1 Project.")).toBeVisible();
  expect((await calls(page, "create_project")).map((c) => (c.args as { addOpenIssues: boolean }).addOpenIssues)).toEqual([
    false,
  ]);
});

test("choosing a Project unchecks the new one; unchecked, nothing is created", async ({ page }) => {
  await signedIn(page, { repos: [], projects: [] });
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Sources" })).toBeFocused();
  await page.keyboard.press("Space"); // kuxyy/pard
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Space"); // kuxyy/notes
  await expect(createBox(page)).toHaveAccessibleName("Create a Project for these repositories");
  await expect(page.getByRole("textbox", { name: "Project title" })).toHaveValue("kuxyy");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Space"); // Roadmap
  await expect(createBox(page)).not.toBeChecked();
  await expect(page.getByRole("textbox", { name: "Project title" })).toHaveCount(0);

  await page.keyboard.press("Enter");
  await expect(page.getByText("Syncing 2 repositories and 1 Project.")).toBeVisible();
  expect(await calls(page, "create_project")).toHaveLength(0);
});

test("an empty title or a refused create keeps the picker open and says why", async ({ page }) => {
  await signedIn(page, { repos: [], projects: [] }, { create_project: failure("a Project needs a title") });
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Sources" })).toBeFocused();
  await page.keyboard.press("Space");
  await page.getByRole("textbox", { name: "Project title" }).fill("  ");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("alert")).toHaveText("Give the new Project a title, or uncheck it.");
  expect(await calls(page, "set_sources")).toHaveLength(0);

  await page.getByRole("textbox", { name: "Project title" }).fill("pard");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("alert")).toHaveText("Sources saved; the Project was not created: a Project needs a title");
  await expect(page.getByRole("heading", { name: "Sources" })).toBeVisible();
});

test("a Project being created shows in the picker, chosen, and the step starts unchecked", async ({ page }) => {
  const creating = {
    ...projectView("new-project-1", "pard", { status: [["Todo", "Todo"]], priorityName: "Priority" }),
    write: { state: "Pending" },
  };
  await signedIn(
    page,
    { repos: ["kuxyy/pard"], projects: [{ id: "new-project-1", title: "pard" }] },
    { snapshot: { issues: [], project_items: [], projects: [creating] } },
  );
  await page.goto("/");
  await expect(page.getByText("Syncing 1 repository and 1 Project.")).toBeVisible();
  await page.keyboard.press("Control+Comma");
  await expect(option(page, "pard being created")).toHaveAttribute("aria-selected", "true");
  // A Project is chosen: the step starts unchecked.
  await expect(createBox(page)).not.toBeChecked();
});

const PLAIN = projectView("PVT_plain", "Planning", { status: [["Todo", "Todo"]], priorityName: null });

test("a field a chosen Project lacks is added only when asked, by click or keyboard", async ({ page }) => {
  await signedIn(
    page,
    { repos: [], projects: [{ id: "PVT_plain", title: "Planning" }] },
    {
      available_sources: { repos: [], projects: [{ id: "PVT_plain", title: "Planning", owner: "kuxyy", closed: false }] },
      snapshot: { issues: [], project_items: [], projects: [PLAIN] },
    },
  );
  await page.goto("/");
  await expect(page.getByText("Syncing 0 repositories and 1 Project.")).toBeVisible();
  await page.keyboard.press("Control+Comma");
  const line = page.getByRole("group", { name: "Fields of Planning" });
  await expect(line).toHaveText(
    "Status: Status · Priority: not found Add it · Cycle: not found Add it · Estimate: not found Add it",
  );
  await page.screenshot({ path: "test-results/sources-add-field.png" });
  await line.getByRole("button", { name: "Add the Priority field" }).click();
  expect((await calls(page, "add_project_field")).map((c) => c.args)).toEqual([
    { projectId: "PVT_plain", field: "Priority" },
  ]);

  // By keyboard: the button keeps its Enter, the list does not save.
  await line.getByRole("button", { name: "Add the Estimate field" }).focus();
  await page.keyboard.press("Enter");
  expect((await calls(page, "add_project_field")).map((c) => c.args)).toEqual([
    { projectId: "PVT_plain", field: "Priority" },
    { projectId: "PVT_plain", field: "Estimate" },
  ]);
  expect(await calls(page, "set_sources")).toHaveLength(0);

  // The engine's Project: mapped at once to the new field; a refusal says why.
  const added = {
    ...PLAIN,
    fields: [...PLAIN.fields, { id: "new-priority-1", name: "Priority", data_type: "SingleSelect", options: [], iterations: [] }],
    mapping: { ...PLAIN.mapping, priority_field_id: "new-priority-1" },
    priority_field_name: "Priority",
    write: { state: "Pending" },
  };
  await answer(page, "fetch", { issues: [], project_items: [], projects: [added] });
  await emit(page, "changed", { entity: "Projects", ids: ["PVT_plain"] });
  await expect(line).toHaveText(
    "Status: Status · Priority: Priority · Cycle: not found Add it · Estimate: not found Add it",
  );
  await answer(page, "fetch", {
    issues: [],
    project_items: [],
    projects: [{ ...PLAIN, write: { state: "Rejected", reason: "Name has already been taken" } }],
  });
  await emit(page, "changed", { entity: "Projects", ids: ["PVT_plain"] });
  await expect(line.getByRole("alert")).toHaveText("GitHub refused the change: Name has already been taken");
});
