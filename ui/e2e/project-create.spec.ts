import { expect, test, type Page } from "@playwright/test";
import { answer, calls, emit, EMPTY_SNAPSHOT, failure, issueView, mockIpc, projectView, snap } from "./tauri-mock.ts";

// pard's default Project, created from the sources picker, and a field added to an imported
// Project (ADR-0011 decisions 2, 4 and 8). The engine's chain is tested in Rust; here only the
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
  // GitHub's auto-add is never a step: no link to GitHub here.
  await expect(panel).not.toContainText(/workflows|GitHub's auto-add/i);
  await expect(panel.getByRole("button", { name: /↗/ })).toHaveCount(0);
  await snap(page, "test-results/sources-new-project.png");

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
  await snap(page, "test-results/main-project-creating.png");

  // GitHub confirmed it: the hint points to the Project's settings in Sources, not to GitHub.
  const temporaryId = (created?.args as { temporaryId: string }).temporaryId;
  await emit(page, "project-created", {
    temporary_id: temporaryId,
    node_id: "PVT_new",
    url: "https://github.com/users/kuxyy/projects/12",
  });
  await expect(hint).toHaveText("Project “pard work” created. How new issues get into it is set in Sources.Open SourcesDismiss");
  await expect(hint.getByRole("button", { name: /Workflows|↗/ })).toHaveCount(0);
  await snap(page, "test-results/main-project-created.png");
  await hint.getByRole("button", { name: "Open Sources" }).click();
  await expect(page.getByRole("heading", { name: "Sources" })).toBeVisible();
  expect(await calls(page, "open_workflows")).toHaveLength(0);

  // The chosen sources name GitHub's id from now on, and nothing is created twice.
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
  // Not the first setup: the step comes unchecked, and checking it is enough.
  await expect(createBox(page)).not.toBeChecked();
  await createBox(page).check();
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
    "Status: Status · Priority: not found Add it · Cycle: not found Add it · Estimate: not found Add it · Auto-add: on · Initial status: Project default",
  );
  await snap(page, "test-results/sources-add-field.png");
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
    "Status: Status · Priority: Priority · Cycle: not found Add it · Estimate: not found Add it · Auto-add: on · Initial status: Project default",
  );
  await answer(page, "fetch", {
    issues: [],
    project_items: [],
    projects: [{ ...PLAIN, write: { state: "Rejected", reason: "Name has already been taken" } }],
  });
  await emit(page, "changed", { entity: "Projects", ids: ["PVT_plain"] });
  await expect(line.getByRole("alert")).toHaveText("GitHub refused the change: Name has already been taken");
});

test("Create a Project comes checked only on the first setup; saving without it is remembered", async ({ page }) => {
  await signedIn(page, { repos: [], projects: [] });
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Sources" })).toBeFocused();
  await page.keyboard.press("Space"); // kuxyy/pard
  await expect(createBox(page)).toBeChecked();
  await createBox(page).uncheck();
  await page.getByRole("listbox", { name: "Sources" }).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByText("Syncing 1 repository and 0 Projects.")).toBeVisible();
  expect(await calls(page, "decline_project")).toHaveLength(1);
  expect(await calls(page, "create_project")).toHaveLength(0);
});

test("after repositories were saved without a Project, the first setup comes unchecked", async ({ page }) => {
  // Every source removed later: the picker is empty again, but the engine remembers.
  await signedIn(page, { repos: [], projects: [] }, { create_project_checked: false });
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Sources" })).toBeFocused();
  await page.keyboard.press("Space"); // kuxyy/pard
  await expect(createBox(page)).not.toBeChecked();
  await expect(page.getByRole("textbox", { name: "Project title" })).toHaveCount(0);
  // No Project chosen: no workflows to read.
  expect(await calls(page, "refresh_project_workflows")).toHaveLength(0);
});

test("auto-add is turned off and on per Project from its mapping line", async ({ page }) => {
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
  const toggle = line.getByRole("button", { name: "Auto-add: on" });
  await expect(toggle).toHaveAttribute("aria-pressed", "true");
  // kuxyy/pard, its only linked repository, is not chosen: auto-add has nothing to read.
  await expect(toggle).toHaveAttribute(
    "title",
    /pard adds nothing yet: none of this Project's linked repositories \(kuxyy\/pard\) is chosen/,
  );
  // Under the line, pard's auto-add told from GitHub's, with the link to its Workflows page.
  const note = page.getByRole("note", { name: "Auto-add of Planning" });
  await expect(note).toHaveText(
    "pard adds issues created outside it on its next sync (about 30 s, up to 5 min in the background), only " +
      "while it is open, and catches up when it opens. GitHub's auto-add is optional: it only helps issues " +
      "enter while pard is closed, which matters when agents read the Project. With pard closed, issues GitHub's " +
      "auto-add brings in get GitHub's status. GitHub's auto-add ↗ · Refresh workflows",
  );
  await note.getByRole("button", { name: "GitHub's auto-add ↗" }).click();
  // The Project's id goes along: its workflows are read when pard is focused again (Issue #35).
  expect((await calls(page, "open_workflows")).map((c) => c.args)).toEqual([
    { projectId: "PVT_plain", url: "https://github.com/users/kuxyy/projects/1/workflows" },
  ]);
  await expect(page.getByRole("heading", { name: "Sources" })).toBeVisible();
  await toggle.click();
  const off = line.getByRole("button", { name: "Auto-add: off" });
  await expect(off).toHaveAttribute("aria-pressed", "false");
  await snap(page, "test-results/sources-auto-add-off.png");

  // By keyboard: the button keeps its Enter, the list does not save.
  await off.focus();
  await page.keyboard.press("Enter");
  await expect(line.getByRole("button", { name: "Auto-add: on" })).toBeFocused();
  expect((await calls(page, "set_auto_add")).map((c) => c.args)).toEqual([
    { projectId: "PVT_plain", on: false },
    { projectId: "PVT_plain", on: true },
  ]);
  expect(await calls(page, "set_sources")).toHaveLength(0);

  // A refusal goes back to what it was and says why.
  await answer(page, "set_auto_add", failure("state.db is locked"));
  await line.getByRole("button", { name: "Auto-add: on" }).click();
  await expect(page.getByRole("alert")).toHaveText("state.db is locked");
  await expect(line.getByRole("button", { name: "Auto-add: on" })).toBeVisible();

  // The engine's Project says what it is.
  await answer(page, "fetch", { issues: [], project_items: [], projects: [{ ...PLAIN, auto_add: false }] });
  await emit(page, "changed", { entity: "Projects", ids: ["PVT_plain"] });
  await expect(line.getByRole("button", { name: "Auto-add: off" })).toBeVisible();
});

test("the initial status for new issues is chosen per Project from its mapping line", async ({ page }) => {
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
      available_sources: { repos: [], projects: [{ id: "PVT_plan", title: "Planning", owner: "kuxyy", closed: false }] },
      snapshot: { issues: [], project_items: [], projects: [plan] },
    },
  );
  await page.goto("/");
  await expect(page.getByText("Syncing 0 repositories and 1 Project.")).toBeVisible();
  await page.keyboard.press("Control+Comma");
  const line = page.getByRole("group", { name: "Fields of Planning" });
  const button = line.getByRole("button", { name: "Initial status: Project default" });
  await expect(button).toHaveAttribute("title", /new issues .* Project's default/);

  // A menu of the Project's status options, after "Project default".
  await button.click();
  const menu = line.getByRole("menu", { name: "Initial status" });
  await expect(menu.getByRole("menuitemradio")).toHaveText(["Project default", "Backlog", "Todo", "Done"]);
  // The click lands right after the hover's render is committed and before the browser paints:
  // a focus moved to the hovered option after paint (a passive effect) would run then, after the
  // click put the focus on the button, and leave it on an option about to be removed. On CI the
  // button was left without focus now and then.
  await menu.getByRole("menuitemradio", { name: "Done" }).evaluate((option: HTMLElement) => {
    const observer = new MutationObserver(() => {
      if (!option.classList.contains("active")) return;
      observer.disconnect();
      option.click();
    });
    observer.observe(option, { attributes: true, attributeFilter: ["class"] });
    option.dispatchEvent(new MouseEvent("mouseover", { bubbles: true }));
  });
  await expect(line.getByRole("button", { name: "Initial status: Done" })).toBeFocused();
  expect((await calls(page, "set_initial_status")).map((c) => c.args)).toEqual([
    { projectId: "PVT_plan", optionId: "PVT_plan_status_2" },
  ]);
  expect(await calls(page, "set_sources")).toHaveLength(0);
  await snap(page, "test-results/sources-initial-status.png");

  // A refusal goes back to what it was and says why.
  await answer(page, "set_initial_status", failure("state.db is locked"));
  await line.getByRole("button", { name: "Initial status: Done" }).click();
  await line.getByRole("menu", { name: "Initial status" }).getByRole("menuitemradio", { name: "Project default" }).click();
  await expect(page.getByRole("alert")).toHaveText("state.db is locked");
  await expect(line.getByRole("button", { name: "Initial status: Done" })).toBeVisible();

  // The note says what GitHub's auto-add does with pard closed.
  await expect(page.getByRole("note", { name: "Auto-add of Planning" })).toContainText(
    "With pard closed, issues GitHub's auto-add brings in get GitHub's status.",
  );

  // The engine's Project says what it is.
  await answer(page, "fetch", { issues: [], project_items: [], projects: [{ ...plan, initial_status: "PVT_plan_status_0" }] });
  await emit(page, "changed", { entity: "Projects", ids: ["PVT_plan"] });
  await expect(line.getByRole("button", { name: "Initial status: Backlog" })).toBeVisible();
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
      available_sources: { repos: [], projects: [{ id: "PVT_plan", title: "Planning", owner: "kuxyy", closed: false }] },
      snapshot: { issues: [], project_items: [], projects: [plan] },
    },
  );
  await page.goto("/");
  await expect(page.getByText("Syncing 0 repositories and 1 Project.")).toBeVisible();
  await page.keyboard.press("Control+Comma");
  const line = page.getByRole("group", { name: "Fields of Planning" });
  await expect(line).toContainText("Initial status: Set by GitHub: Todo");
  await expect(line.getByRole("button", { name: /Initial status/ })).toHaveCount(0);
  const note = page.getByRole("note", { name: "Auto-add of Planning" });
  await expect(note).toContainText(
    "GitHub's “Item added to project” sets the initial status; turn it off there to choose it in pard.",
  );
  await expect(note.getByRole("button", { name: "GitHub's auto-add ↗" })).toBeVisible();
  await snap(page, "test-results/sources-initial-status-by-github.png");

  // Not learned yet: no status named.
  await answer(page, "fetch", { issues: [], project_items: [], projects: [{ ...plan, github_status: null }] });
  await emit(page, "changed", { entity: "Projects", ids: ["PVT_plan"] });
  await expect(line).toContainText("Initial status: Set by GitHub");
  await expect(line).not.toContainText("Set by GitHub:");
});

test("a Project whose page is not known yet has no link to GitHub", async ({ page }) => {
  const unknown = projectView("PVT_plain", "Planning", { status: [["Todo", "Todo"]], url: null });
  await signedIn(
    page,
    { repos: [], projects: [{ id: "PVT_plain", title: "Planning" }] },
    {
      available_sources: { repos: [], projects: [{ id: "PVT_plain", title: "Planning", owner: "kuxyy", closed: false }] },
      snapshot: { issues: [], project_items: [], projects: [unknown] },
    },
  );
  await page.goto("/");
  await expect(page.getByText("Syncing 0 repositories and 1 Project.")).toBeVisible();
  await page.keyboard.press("Control+Comma");
  await expect(page.getByRole("group", { name: "Fields of Planning" })).toBeVisible();
  await expect(page.getByRole("note", { name: "Auto-add of Planning" })).toHaveCount(0);
});

test("GitHub's workflows are read again when Sources opens and from Refresh workflows", async ({ page }) => {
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
      available_sources: { repos: [], projects: [{ id: "PVT_plan", title: "Planning", owner: "kuxyy", closed: false }] },
      snapshot: { issues: [], project_items: [], projects: [plan] },
    },
  );
  await page.goto("/");
  await expect(page.getByText("Syncing 0 repositories and 1 Project.")).toBeVisible();
  expect(await calls(page, "refresh_project_workflows")).toHaveLength(0);
  await page.keyboard.press("Control+Comma");
  const line = page.getByRole("group", { name: "Fields of Planning" });
  await expect(line).toContainText("Initial status: Set by GitHub: Todo");
  // Opening Sources reads every chosen Project's workflows.
  await expect
    .poll(async () => (await calls(page, "refresh_project_workflows")).map((c) => c.args))
    .toEqual([{ projectId: null }]);

  const note = page.getByRole("note", { name: "Auto-add of Planning" });
  const refresh = note.getByRole("button", { name: "Refresh workflows" });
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
  await expect(line.getByRole("button", { name: /Initial status/ })).toBeVisible();

  // A refusal says why.
  await answer(page, "refresh_project_workflows", failure("the engine is closed"));
  await refresh.click();
  await expect(page.getByRole("alert")).toHaveText("the engine is closed");
});
