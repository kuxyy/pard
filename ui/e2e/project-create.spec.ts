import { expect, test, type Page } from "@playwright/test";
import { answer, calls, emit, EMPTY_SNAPSHOT, failure, mockIpc, projectView, snap } from "./tauri-mock.ts";
import { expectHint } from "./tooltip.ts";
import { expectOptions, pickOption } from "./select.ts";
import { expectSyncInfo } from "./sync-info.ts";

// The Project of each chosen repository, picked in the sources picker, and a field added to an imported
// Project (ADR-0011 decisions 2, 4 and 8). The engine's chain is tested in Rust; here only the
// choice under each repository, its keys and focus, and what is shown.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

const AVAILABLE = {
  repos: [
    { full_name: "kuxyy/pard", private: false, archived: false },
    { full_name: "kuxyy/notes", private: true, archived: false },
  ],
  projects: [{ id: "PVT_roadmap", title: "Roadmap", owner: "kuxyy", closed: false, repositories: [] }],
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
const projectOf = (page: Page, repo: string) => page.getByRole("combobox", { name: `Project of ${repo}` });
/** One of a chosen Project's settings: `Priority field`, `Initial status`. */
const setting = (page: Page, name: string, project = "Planning") =>
  page.getByRole("combobox", { name: `${name} of ${project}`, exact: true });
const settingsOf = (page: Page, project = "Planning") =>
  page.getByRole("group", { name: `Settings of ${project}`, exact: true });
const save = (page: Page) => page.getByRole("button", { name: "Save" });
const temporary = expect.stringMatching(/^new-project-[a-z0-9]+-[a-z0-9]+$/) as unknown;

test("a chosen repository gets a new Project, named and created by keyboard", async ({ page }) => {
  await signedIn(page, { repos: [], projects: [] });
  await page.goto("/");
  const list = page.getByRole("listbox", { name: "Sources" });
  await expect(list).toBeFocused();
  await expect(page.getByRole("combobox")).toHaveCount(0);

  await page.keyboard.press("Space"); // kuxyy/pard
  const select = projectOf(page, "kuxyy/pard");
  await expect(select).toHaveText("New Project");
  const title = page.getByRole("textbox", { name: "Title of the new Project of kuxyy/pard" });
  await expect(title).toHaveValue("pard");
  await snap(page, "test-results/sources-repo-project.png");

  // Tab goes from the list to the choice; its keys are its own.
  await page.keyboard.press("Tab");
  await expect(select).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(title).toBeFocused();
  await page.keyboard.press("Control+A");
  await page.keyboard.type("pard work");
  await expect(title).toHaveValue("pard work");
  await expect(option(page, "kuxyy/pard")).toHaveAttribute("aria-selected", "true");
  // Esc gives the keys back to the list.
  await page.keyboard.press("Escape");
  await expect(list).toBeFocused();

  await page.keyboard.press("Enter");
  await expectSyncInfo(page, "Syncing 1 repository and 1 Project.");
  expect((await calls(page, "set_sources")).map((c) => c.args)).toEqual([
    { sources: { repos: ["kuxyy/pard"], projects: [] } },
  ]);
  const created = await calls(page, "create_project");
  expect(created.map((c) => c.args)).toEqual([{ temporaryId: temporary, title: "pard work", repos: ["kuxyy/pard"] }]);
  expect(await calls(page, "link_repository")).toHaveLength(0);
  const hint = page.getByRole("status", { name: "New Project" });
  await expect(hint).toHaveText("Creating the Project “pard work” on GitHub…");
  await snap(page, "test-results/main-project-creating.png");

  // GitHub confirmed it: the hint points to the Project's settings in Sources, not to GitHub.
  const temporaryId = (created[0]?.args as { temporaryId: string }).temporaryId;
  await emit(page, "project-created", {
    temporary_id: temporaryId,
    node_id: "PVT_new",
    url: "https://github.com/users/kuxyy/projects/12",
  });
  await expect(hint).toHaveText("Project “pard work” created. How new issues get into it is set in Sources.Open SourcesDismiss");
  await snap(page, "test-results/main-project-created.png");
  await hint.getByRole("button", { name: "Open Sources" }).click();
  await expect(page.getByRole("heading", { name: "Sources" })).toBeVisible();
  expect(await calls(page, "open_workflows")).toHaveLength(0);
});

test("a repository picks a chosen Project and is linked to it; another joins its new one", async ({ page }) => {
  await signedIn(page, { repos: [], projects: [] });
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Sources" })).toBeFocused();
  await page.keyboard.press("Space"); // kuxyy/pard
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Space"); // kuxyy/notes
  await expectOptions(projectOf(page, "kuxyy/notes"), ["New Project", "New Project “pard” (of kuxyy/pard)"]);
  await page.keyboard.press("Escape");
  await option(page, "Roadmap").click();
  await pickOption(projectOf(page, "kuxyy/pard"), "Roadmap");
  await pickOption(projectOf(page, "kuxyy/notes"), "Roadmap");
  await snap(page, "test-results/sources-link-project.png");
  await save(page).click();
  await expectSyncInfo(page, "Syncing 2 repositories and 1 Project.");
  expect(await calls(page, "create_project")).toHaveLength(0);
  expect((await calls(page, "link_repository")).map((c) => c.args)).toEqual([
    { projectId: "PVT_roadmap", repo: "kuxyy/pard" },
    { projectId: "PVT_roadmap", repo: "kuxyy/notes" },
  ]);
  // The Project is chosen before anything is linked to it.
  const order = (await page.evaluate(() => window.__pardMock.calls.map((c) => c.cmd))).filter((c) =>
    ["set_sources", "link_repository"].includes(c),
  );
  expect(order).toEqual(["set_sources", "link_repository", "link_repository"]);
});

test("two repositories in one new Project create it once", async ({ page }) => {
  await signedIn(page, { repos: [], projects: [] });
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Sources" })).toBeFocused();
  await page.keyboard.press("Space");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Space");
  await pickOption(projectOf(page, "kuxyy/notes"), "New Project “pard” (of kuxyy/pard)");
  await save(page).click();
  await expectSyncInfo(page, "Syncing 2 repositories and 1 Project.");
  expect((await calls(page, "create_project")).map((c) => c.args)).toEqual([
    { temporaryId: temporary, title: "pard", repos: ["kuxyy/pard", "kuxyy/notes"] },
  ]);
});

test("Save waits while a repository has no Project; an older one says it needs one", async ({ page }) => {
  await signedIn(
    page,
    { repos: ["kuxyy/notes"], projects: [{ id: "PVT_roadmap", title: "Roadmap" }] },
    { snapshot: { issues: [], project_items: [], projects: [projectView("PVT_roadmap", "Roadmap")] } },
  );
  await page.goto("/");
  // Its Project lists kuxyy/pard only: the sidebar says kuxyy/notes needs one.
  const notice = page.getByRole("status", { name: "Repositories without a Project" });
  await expect(notice).toContainText("Some repositories need a Project.");
  await snap(page, "test-results/main-needs-project.png");
  await notice.getByRole("button", { name: "Open Sources" }).click();

  const line = page.getByRole("group", { name: "Project of kuxyy/notes" });
  await expect(line).toContainText("Needs a Project");
  await expect(projectOf(page, "kuxyy/notes")).toHaveText("Choose a Project");
  await expect(save(page)).toHaveAttribute("aria-disabled", "true");
  await expectHint(page, save(page), "Choose a Project for kuxyy/notes.");
  await page.getByRole("listbox", { name: "Sources" }).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("alert")).toHaveText("Choose a Project for kuxyy/notes.");
  expect(await calls(page, "set_sources")).toHaveLength(0);
  await snap(page, "test-results/sources-needs-project.png");

  await pickOption(projectOf(page, "kuxyy/notes"), "Roadmap");
  await expect(save(page)).not.toHaveAttribute("aria-disabled", "true");
  await expect(page.getByRole("alert")).toHaveCount(0);
  await save(page).click();
  await expect(page.getByRole("heading", { name: "Sources" })).toHaveCount(0);
  expect((await calls(page, "link_repository")).map((c) => c.args)).toEqual([
    { projectId: "PVT_roadmap", repo: "kuxyy/notes" },
  ]);
});

test("a repository already linked shows its Project and needs nothing", async ({ page }) => {
  await signedIn(
    page,
    { repos: ["kuxyy/pard"], projects: [{ id: "PVT_roadmap", title: "Roadmap" }] },
    { snapshot: { issues: [], project_items: [], projects: [projectView("PVT_roadmap", "Roadmap")] } },
  );
  await page.goto("/");
  await expectSyncInfo(page, "Syncing 1 repository and 1 Project.");
  await expect(page.getByRole("status", { name: "Repositories without a Project" })).toHaveCount(0);
  await page.keyboard.press("Control+Comma");
  await expect(page.getByRole("group", { name: "Project of kuxyy/pard" })).toHaveText("Roadmap");
  await save(page).click();
  await expect(page.getByRole("heading", { name: "Sources" })).toHaveCount(0);
  expect(await calls(page, "create_project")).toHaveLength(0);
  expect(await calls(page, "link_repository")).toHaveLength(0);
});

test("an empty title or a refused create keeps the picker open and says why", async ({ page }) => {
  await signedIn(page, { repos: [], projects: [] }, { create_project: failure("a Project needs a title") });
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Sources" })).toBeFocused();
  await page.keyboard.press("Space");
  const title = page.getByRole("textbox", { name: "Title of the new Project of kuxyy/pard" });
  await title.fill("  ");
  await title.press("Enter");
  await expect(page.getByRole("alert")).toHaveText("Give the new Project of kuxyy/pard a title.");
  expect(await calls(page, "set_sources")).toHaveLength(0);

  await title.fill("pard");
  await title.press("Enter");
  await expect(page.getByRole("alert")).toHaveText("Sources saved; a Project was not created: a Project needs a title");
  await expect(page.getByRole("heading", { name: "Sources" })).toBeVisible();
});

test("a Project being created shows in the picker, chosen, with its repository", async ({ page }) => {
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
  await expectSyncInfo(page, "Syncing 1 repository and 1 Project.");
  await page.keyboard.press("Control+Comma");
  await expect(option(page, "pard being created")).toHaveAttribute("aria-selected", "true");
  await expect(page.getByRole("group", { name: "Project of kuxyy/pard" })).toHaveText("pard");
});

const PLAIN = projectView("PVT_plain", "Planning", { status: [["Todo", "Todo"]], priorityName: null });

test("a field a chosen Project lacks is added only when asked, by click or keyboard", async ({ page }) => {
  await signedIn(
    page,
    { repos: [], projects: [{ id: "PVT_plain", title: "Planning" }] },
    {
      available_sources: { repos: [], projects: [{ id: "PVT_plain", title: "Planning", owner: "kuxyy", closed: false, repositories: [] }] },
      snapshot: { issues: [], project_items: [], projects: [PLAIN] },
    },
  );
  await page.goto("/");
  await expectSyncInfo(page, "Syncing 0 repositories and 1 Project.");
  await page.keyboard.press("Control+Comma");
  const line = settingsOf(page);
  const add = (field: string) => line.getByRole("button", { name: `Add the ${field} field` });
  await expect(setting(page, "Status field")).toHaveText("Status");
  // Status could play priority, so there is a menu; no field can be the cycle or the estimate.
  await expect(setting(page, "Priority field")).toHaveText("None");
  await expect(setting(page, "Cycle field")).toHaveCount(0);
  await expect(setting(page, "Estimate field")).toHaveCount(0);
  await expect(line.getByText("Not set", { exact: true })).toHaveCount(2);
  for (const field of ["Priority", "Cycle", "Estimate"]) await expect(add(field)).toBeVisible();
  await snap(page, "test-results/sources-add-field.png");
  await add("Priority").click();
  expect((await calls(page, "add_project_field")).map((c) => c.args)).toEqual([
    { projectId: "PVT_plain", field: "Priority" },
  ]);

  // By keyboard: the button keeps its Enter, the list does not save.
  await add("Estimate").focus();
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
  await expect(setting(page, "Priority field")).toHaveText("Priority");
  await expect(add("Priority")).toHaveCount(0);
  await expect(add("Cycle")).toBeVisible();
  await answer(page, "fetch", {
    issues: [],
    project_items: [],
    projects: [{ ...PLAIN, write: { state: "Rejected", reason: "Name has already been taken" } }],
  });
  await emit(page, "changed", { entity: "Projects", ids: ["PVT_plain"] });
  await expect(page.getByRole("alert")).toHaveText("GitHub refused the change: Name has already been taken");
});

test("auto-add has no switch: the settings say it is on and link GitHub's Workflows page", async ({ page }) => {
  await signedIn(
    page,
    { repos: [], projects: [{ id: "PVT_plain", title: "Planning" }] },
    {
      available_sources: { repos: [], projects: [{ id: "PVT_plain", title: "Planning", owner: "kuxyy", closed: false, repositories: [] }] },
      snapshot: { issues: [], project_items: [], projects: [PLAIN] },
    },
  );
  await page.goto("/");
  await expectSyncInfo(page, "Syncing 0 repositories and 1 Project.");
  await page.keyboard.press("Control+Comma");
  const settings = settingsOf(page);
  await expect(settings).toContainText("Always on");
  await expect(settings).toContainText(
    "Open issues of linked repositories enter while pard is open, on its next sync (up to 5 min).",
  );
  await expect(settings.getByRole("button", { name: /Auto-add/ })).toHaveCount(0);
  // GitHub's own, told apart from pard's, with the link to its Workflows page.
  await expect(settings).toContainText(
    "Optional. GitHub's auto-add brings issues in while pard is closed, with GitHub's status.",
  );
  await settings.getByRole("button", { name: "Open GitHub workflows of Planning" }).click();
  // The Project's id goes along: its workflows are read when pard is focused again (Issue #35).
  expect((await calls(page, "open_workflows")).map((c) => c.args)).toEqual([
    { projectId: "PVT_plain", url: "https://github.com/users/kuxyy/projects/1/workflows" },
  ]);
  await expect(page.getByRole("heading", { name: "Sources" })).toBeVisible();
});

test("the initial status for new issues is chosen per Project in its settings", async ({ page }) => {
  const plan = projectView("PVT_plan", "Planning", {
    status: [
      ["Backlog", "Backlog"],
      ["Todo", "Todo"],
      ["Done", "Done"],
    ],
    priorityName: null,
  });
  await signedIn(
    page,
    { repos: [], projects: [{ id: "PVT_plan", title: "Planning" }] },
    {
      available_sources: { repos: [], projects: [{ id: "PVT_plan", title: "Planning", owner: "kuxyy", closed: false, repositories: [] }] },
      snapshot: { issues: [], project_items: [], projects: [plan] },
    },
  );
  await page.goto("/");
  await expectSyncInfo(page, "Syncing 0 repositories and 1 Project.");
  await page.keyboard.press("Control+Comma");
  const initial = setting(page, "Initial status");
  await expect(initial).toHaveText("Project default");
  await expect(settingsOf(page)).toContainText("For issues that enter with no status.");
  // The Project's status options, after "Project default".
  await expectOptions(initial, ["Project default", "Backlog", "Todo", "Done"]);
  await pickOption(initial, "Done");
  await expect(initial).toBeFocused();
  await expect(initial).toHaveText("Done");
  expect((await calls(page, "set_initial_status")).map((c) => c.args)).toEqual([
    { projectId: "PVT_plan", optionId: "PVT_plan_status_2" },
  ]);
  expect(await calls(page, "set_sources")).toHaveLength(0);
  await snap(page, "test-results/sources-initial-status.png");

  // A refusal goes back to what it was and says why.
  await answer(page, "set_initial_status", failure("state.db is locked"));
  await pickOption(initial, "Project default");
  await expect(page.getByRole("alert")).toHaveText("state.db is locked");
  await expect(initial).toHaveText("Done");

  // The engine's Project says what it is.
  await answer(page, "fetch", { issues: [], project_items: [], projects: [{ ...plan, initial_status: "PVT_plan_status_0" }] });
  await emit(page, "changed", { entity: "Projects", ids: ["PVT_plan"] });
  await expect(initial).toHaveText("Backlog");
});

test("while GitHub's Item added to project is on, the initial status is GitHub's, shown read-only", async ({ page }) => {
  const plan = projectView("PVT_plan", "Planning", {
    status: [
      ["Backlog", "Backlog"],
      ["Todo", "Todo"],
      ["Done", "Done"],
    ],
    priorityName: null,
    initialStatus: "PVT_plan_status_2",
    statusSetByGithub: true,
    githubStatus: "PVT_plan_status_1",
  });
  await signedIn(
    page,
    { repos: [], projects: [{ id: "PVT_plan", title: "Planning" }] },
    {
      available_sources: { repos: [], projects: [{ id: "PVT_plan", title: "Planning", owner: "kuxyy", closed: false, repositories: [] }] },
      snapshot: { issues: [], project_items: [], projects: [plan] },
    },
  );
  await page.goto("/");
  await expectSyncInfo(page, "Syncing 0 repositories and 1 Project.");
  await page.keyboard.press("Control+Comma");
  const settings = settingsOf(page);
  await expect(settings).toContainText("Todo, set by GitHub");
  await expect(setting(page, "Initial status")).toHaveCount(0);
  await expect(settings).toContainText("To choose it here, turn off “Item added to project” on GitHub.");
  await expect(settings.getByRole("button", { name: "Open GitHub workflows of Planning" })).toBeVisible();
  await snap(page, "test-results/sources-initial-status-by-github.png");
  // The sentence itself goes to the page where that is turned off.
  await settings.getByRole("button", { name: "turn off “Item added to project” on GitHub" }).click();
  expect((await calls(page, "open_workflows")).map((c) => c.args)).toEqual([
    { projectId: "PVT_plan", url: "https://github.com/users/kuxyy/projects/1/workflows" },
  ]);

  // Not learned yet: no status named.
  await answer(page, "fetch", { issues: [], project_items: [], projects: [{ ...plan, github_status: null }] });
  await emit(page, "changed", { entity: "Projects", ids: ["PVT_plan"] });
  await expect(settings.getByText("Set by GitHub", { exact: true })).toBeVisible();
});

test("a Project whose page is not known yet has no link to GitHub", async ({ page }) => {
  const unknown = projectView("PVT_plain", "Planning", { status: [["Todo", "Todo"]], url: null });
  await signedIn(
    page,
    { repos: [], projects: [{ id: "PVT_plain", title: "Planning" }] },
    {
      available_sources: { repos: [], projects: [{ id: "PVT_plain", title: "Planning", owner: "kuxyy", closed: false, repositories: [] }] },
      snapshot: { issues: [], project_items: [], projects: [unknown] },
    },
  );
  await page.goto("/");
  await expectSyncInfo(page, "Syncing 0 repositories and 1 Project.");
  await page.keyboard.press("Control+Comma");
  await expect(settingsOf(page)).toContainText("Always on");
  await expect(page.getByRole("button", { name: /GitHub workflows/ })).toHaveCount(0);
});

test("GitHub's workflows are read again when Sources opens and from the settings", async ({ page }) => {
  // Issue #35: a workflow turned on or off on github.com moves no ETag, so pard asks for it.
  const plan = projectView("PVT_plan", "Planning", {
    status: [
      ["Todo", "Todo"],
      ["Done", "Done"],
    ],
    priorityName: null,
    statusSetByGithub: true,
    githubStatus: "PVT_plan_status_0",
  });
  await signedIn(
    page,
    { repos: [], projects: [{ id: "PVT_plan", title: "Planning" }] },
    {
      available_sources: { repos: [], projects: [{ id: "PVT_plan", title: "Planning", owner: "kuxyy", closed: false, repositories: [] }] },
      snapshot: { issues: [], project_items: [], projects: [plan] },
    },
  );
  await page.goto("/");
  await expectSyncInfo(page, "Syncing 0 repositories and 1 Project.");
  expect(await calls(page, "refresh_project_workflows")).toHaveLength(0);
  await page.keyboard.press("Control+Comma");
  const settings = settingsOf(page);
  await expect(settings).toContainText("Todo, set by GitHub");
  // Opening Sources reads every chosen Project's workflows.
  await expect
    .poll(async () => (await calls(page, "refresh_project_workflows")).map((c) => c.args))
    .toEqual([{ projectId: null }]);

  const refresh = settings.getByRole("button", { name: "Refresh GitHub workflows of Planning" });
  await refresh.click();
  expect((await calls(page, "refresh_project_workflows")).map((c) => c.args)).toEqual([
    { projectId: null },
    { projectId: "PVT_plan" },
  ]);
  await expect(page.getByRole("heading", { name: "Sources" })).toBeVisible();
  expect(await calls(page, "set_sources")).toHaveLength(0);
  await snap(page, "test-results/sources-refresh-workflows.png");

  // GitHub's "Item added to project" was turned off: the read brings the Project back, and the
  // initial status is chosen in pard again.
  await answer(page, "fetch", {
    issues: [],
    project_items: [],
    projects: [{ ...plan, status_set_by_github: false, github_status: null }],
  });
  await emit(page, "changed", { entity: "Projects", ids: ["PVT_plan"] });
  await expect(setting(page, "Initial status")).toBeVisible();

  // A refusal says why.
  await answer(page, "refresh_project_workflows", failure("the engine is closed"));
  await refresh.click();
  await expect(page.getByRole("alert")).toHaveText("the engine is closed");
});

// The audit's two ways to double a Project: one the picker already links, and a retried Save
// after GitHub confirmed the new Project.
test("a checked Project that links a repository takes it; a retried Save keeps the created one", async ({ page }) => {
  await signedIn(
    page,
    { repos: [], projects: [] },
    {
      available_sources: {
        repos: AVAILABLE.repos,
        projects: [
          { id: "PVT_roadmap", title: "Roadmap", owner: "kuxyy", closed: false, repositories: ["kuxyy/notes"] },
          { id: "PVT_other", title: "Planning", owner: "kuxyy", closed: false, repositories: [] },
        ],
      },
      create_project: null,
      link_repository: failure("GitHub said no"),
    },
  );
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Sources" })).toBeFocused();
  await option(page, "Roadmap").click();
  await option(page, "kuxyy/notes").click();
  await expect(page.getByRole("group", { name: "Project of kuxyy/notes" })).toHaveText("Roadmap");
  await option(page, "kuxyy/pard").click();
  await option(page, "Planning").click();
  await save(page).click();
  await expect(page.getByRole("heading", { name: "Sources" })).toHaveCount(0);
  expect((await calls(page, "create_project")).map((c) => c.args)).toEqual([
    { temporaryId: temporary, title: "pard", repos: ["kuxyy/pard"] },
  ]);
  expect(await calls(page, "link_repository")).toHaveLength(0);
});

test("a retried Save after a failed link keeps the Project GitHub confirmed", async ({ page }) => {
  await signedIn(page, { repos: [], projects: [] }, { link_repository: failure("GitHub said no") });
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Sources" })).toBeFocused();
  await option(page, "kuxyy/pard").click();
  await option(page, "kuxyy/notes").click();
  await option(page, "Roadmap").click();
  await pickOption(projectOf(page, "kuxyy/notes"), "Roadmap");
  await save(page).click();
  await expect(page.getByRole("alert")).toContainText("a repository was not linked");
  const temporaryId = ((await calls(page, "create_project"))[0]?.args as { temporaryId: string }).temporaryId;

  await emit(page, "project-created", {
    temporary_id: temporaryId,
    node_id: "PVT_new",
    url: "https://github.com/users/kuxyy/projects/12",
  });
  await answer(page, "link_repository", null);
  await save(page).click();
  await expect(page.getByRole("heading", { name: "Sources" })).toHaveCount(0);
  const saved = (await calls(page, "set_sources")).at(-1)?.args as { sources: { projects: { id: string }[] } };
  expect(saved.sources.projects.map((p) => p.id).sort()).toEqual(["PVT_new", "PVT_roadmap"]);
  expect(await calls(page, "create_project")).toHaveLength(1);
});
