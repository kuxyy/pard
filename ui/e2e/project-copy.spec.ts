import { expect, test, type Page } from "@playwright/test";
import {
  answer,
  calls,
  deferred,
  emit,
  EMPTY_SNAPSHOT,
  issueView,
  mockIpc,
  planningView,
  refused,
  settle,
  waiting,
} from "./tauri-mock.ts";
import { expectOptions, openSelect, pickOption } from "./select.ts";

// The dialog that copies planning from a GitHub Project, once (ADR-0012): the permission, the
// Project, what copying would do and what stays out, and what is sent.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };
const ROADMAP = { id: "PVT_1", title: "Roadmap", owner: "acme", url: "https://github.com/orgs/acme/projects/1" };
const BOARD = { id: "PVT_2", title: "Board", owner: "kuxyy", url: "https://github.com/users/kuxyy/projects/2" };
const CODE = { user_code: "ABCD-1234", verification_uri: "https://github.com/login/device", copied: true };
const USED = { status: "Status", priority: "Priority", milestone: "Sprint", estimate: "Size" };
const NOT = { not_chosen: (repo: string) => ({ kind: "not_chosen", repo }) };

const plan = (extra: Record<string, unknown> = {}) => ({
  project_id: "PVT_1",
  project_title: "Roadmap",
  items: 60,
  used: USED,
  status: 20,
  priority: 15,
  effort: 5,
  milestone: 2,
  issues_changed: 42,
  left_out: [],
  ...extra,
});
const ALL_ON = { status: true, priority: true, milestone: true, estimate: true, status_options: [] };

async function start(page: Page, answers: Record<string, unknown> = {}, repos = ["acme/api"]) {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    viewer: "kuxyy",
    sources: { repos, projects: [] },
    available_sources: { repos: [], projects: [] },
    snapshot: {
      ...EMPTY_SNAPSHOT,
      issues: [issueView(1)],
      planning: [
        planningView("acme/api", { statuses: [["Backlog", "Backlog"], ["In progress", "Started"], ["Done", "Completed"]] }),
        planningView("kuxyy/notes", { statuses: [["Backlog", "Backlog"], ["In review", "Started"], ["Todo", "Planned"], ["Won't do", "NotPlanned"]] }),
      ],
    },
    fetch: EMPTY_SNAPSHOT,
    copyable_projects: { needs_permission: false, projects: [ROADMAP] },
    preview_planning_copy: plan(),
    copy_planning: 42,
    allow_project_access: CODE,
    cancel_project_access: null,
    ...answers,
  });
  await page.goto("/");
  await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
}

const dialog = (page: Page) => page.getByRole("dialog", { name: "Copy from a GitHub Project" });
const kind = (page: Page, name: RegExp | string) => dialog(page).getByRole("checkbox", { name });
const copyButton = (page: Page) => dialog(page).getByRole("button", { name: /^(Copy( to)?|Nothing to copy)/ });

async function openFromPalette(page: Page) {
  await page.keyboard.press("Control+k");
  const palette = page.getByRole("dialog", { name: "Command palette" });
  await palette.getByRole("combobox").fill("copy from a github");
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toBeVisible();
}

const previews = async (page: Page) => (await calls(page, "preview_planning_copy")).map((c) => c.args);

test("it opens from the palette and from Sources, never on the first run", async ({ page }) => {
  await start(page);
  await openFromPalette(page);
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);

  await page.locator(".sidebar").getByRole("button", { name: "pard menu" }).click();
  await page.getByRole("menuitem", { name: /Sources/ }).click();
  const link = page.getByRole("button", { name: "Copy from a GitHub Project" });
  await link.click();
  await expect(dialog(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(link).toBeFocused();
});

test("on the first run, before any repository is saved, there is no way in", async ({ page }) => {
  await start(page, {}, []);
  await expect(page.getByRole("button", { name: "Copy from a GitHub Project" })).toHaveCount(0);
  await page.keyboard.press("Control+k");
  const palette = page.getByRole("dialog", { name: "Command palette" });
  await palette.getByRole("combobox").fill("copy from a github");
  await expect(palette.getByRole("option", { name: /Copy from a GitHub Project/ })).toHaveCount(0);
});

test("without the permission it asks, in one sentence, and the button starts the code", async ({ page }) => {
  await start(page, { copyable_projects: { needs_permission: true, projects: [] } });
  await openFromPalette(page);
  await expect(dialog(page).getByText("pard needs your permission to read GitHub Projects. It only reads.")).toBeVisible();
  const allow = dialog(page).getByRole("button", { name: "Allow on GitHub" });
  await expect(allow).toBeFocused();
  await allow.click();
  await expect(dialog(page).getByLabel("Your code")).toHaveText("ABCD-1234");
  await expect(dialog(page).getByText("Waiting for GitHub…")).toBeVisible();
  await expect(dialog(page).getByRole("button", { name: "Cancel" })).toBeVisible();
  expect(await calls(page, "allow_project_access")).toHaveLength(1);
  // The panel around the code belongs to the sign-in illustration: the dialog is already a surface.
  const code = dialog(page).getByRole("region", { name: "Device code" });
  await expect(code).toHaveCSS("box-shadow", "none");
  await expect(code).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
});

test("an approval goes on by itself, to the Project", async ({ page }) => {
  await start(page, { copyable_projects: { needs_permission: true, projects: [] } });
  await openFromPalette(page);
  await dialog(page).getByRole("button", { name: "Allow on GitHub" }).click();
  await expect(dialog(page).getByLabel("Your code")).toBeVisible();
  await answer(page, "copyable_projects", { needs_permission: false, projects: [ROADMAP] });
  await emit(page, "auth-changed", { signed_in: true, problem: null });
  await expect(copyButton(page)).toHaveText("Copy to 42 issues");
  await expect(dialog(page).getByLabel("Your code")).toHaveCount(0);
});

for (const [name, problem] of [
  ["expired", "The code expired. Start again."],
  ["refused", "Access was denied on GitHub."],
  ["another account", "That was mallory's GitHub account, and pard is signed in as kuxyy. Nothing changed."],
] as const) {
  test(`a permission that ${name} says so in danger and offers the button again`, async ({ page }) => {
    await start(page, { copyable_projects: { needs_permission: true, projects: [] } });
    await openFromPalette(page);
    await dialog(page).getByRole("button", { name: "Allow on GitHub" }).click();
    await expect(dialog(page).getByLabel("Your code")).toBeVisible();
    await emit(page, "auth-changed", { signed_in: true, problem });
    const message = dialog(page).getByRole("alert");
    await expect(message).toHaveText(problem);
    await expect(message).toHaveClass(/problem/);
    await expect(dialog(page).getByRole("button", { name: "Allow on GitHub" })).toBeFocused();
    await dialog(page).getByRole("button", { name: "Allow on GitHub" }).click();
    expect(await calls(page, "allow_project_access")).toHaveLength(2);
  });
}

test("a failure to even start the permission says why and offers the button again", async ({ page }) => {
  await start(page, {
    copyable_projects: { needs_permission: true, projects: [] },
    allow_project_access: refused("x", "GitHub could not be reached."),
  });
  await openFromPalette(page);
  await dialog(page).getByRole("button", { name: "Allow on GitHub" }).click();
  await expect(dialog(page).getByRole("alert")).toContainText("GitHub could not be reached.");
  await expect(dialog(page).getByRole("button", { name: "Allow on GitHub" })).toBeVisible();
});

test("Cancel, and Esc, close the dialog and cancel a request for the permission still waiting", async ({ page }) => {
  await start(page, { copyable_projects: { needs_permission: true, projects: [] } });
  await openFromPalette(page);
  await dialog(page).getByRole("button", { name: "Allow on GitHub" }).click();
  await expect(dialog(page).getByLabel("Your code")).toBeVisible();
  await dialog(page).getByRole("button", { name: "Cancel" }).click();
  await expect(dialog(page)).toHaveCount(0);
  expect(await calls(page, "cancel_project_access")).toHaveLength(1);

  await openFromPalette(page);
  await dialog(page).getByRole("button", { name: "Allow on GitHub" }).click();
  await expect(dialog(page).getByLabel("Your code")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
  expect(await calls(page, "cancel_project_access")).toHaveLength(2);

  // Closing where nothing waits cancels nothing.
  await openFromPalette(page);
  await page.keyboard.press("Escape");
  expect(await calls(page, "cancel_project_access")).toHaveLength(2);
});

test("a permission that ended in nothing, when asked again, is asked for again", async ({ page }) => {
  await start(page, { copyable_projects: { needs_permission: true, projects: [] } });
  await openFromPalette(page);
  await dialog(page).getByRole("button", { name: "Allow on GitHub" }).click();
  await expect(dialog(page).getByLabel("Your code")).toBeVisible();
  // The wait ended (cancelled elsewhere): no problem, and the permission is still missing.
  await emit(page, "auth-changed", { signed_in: true, problem: null });
  await expect(dialog(page).getByRole("button", { name: "Allow on GitHub" })).toBeVisible();
  await expect(dialog(page).getByRole("alert")).toHaveCount(0);
});

test("one Project is already picked: its title with the owner beside it", async ({ page }) => {
  await start(page);
  await openFromPalette(page);
  await expect(dialog(page).getByText("Roadmap")).toBeVisible();
  await expect(dialog(page).getByText("acme", { exact: true })).toBeVisible();
  await expect(dialog(page).getByRole("combobox")).toHaveCount(0);
  await expect(kind(page, /^Status/)).toBeFocused();
  expect(await previews(page)).toEqual([{ projectId: "PVT_1", choices: ALL_ON, refresh: true }]);
});

test("with several Projects a select offers them, and picking one reads it", async ({ page }) => {
  await start(page, { copyable_projects: { needs_permission: false, projects: [ROADMAP, BOARD] } });
  await openFromPalette(page);
  const select = dialog(page).getByRole("combobox", { name: "GitHub Project" });
  await expect(select).toBeFocused();
  await expect(copyButton(page)).toHaveText("Copy");
  await expect(copyButton(page)).toBeDisabled();
  await expectOptions(select, ["Choose a Project", "Roadmap · acme", "Board · kuxyy"]);
  await pickOption(select, "Board · kuxyy");
  await expect(copyButton(page)).toHaveText("Copy to 42 issues");
  expect(await previews(page)).toEqual([{ projectId: "PVT_2", choices: ALL_ON, refresh: true }]);
  await pickOption(select, "Roadmap · acme");
  await expect(copyButton(page)).toBeVisible();
  expect((await previews(page)).at(-1)).toEqual({ projectId: "PVT_1", choices: ALL_ON, refresh: true });
});

test("with no open Project it says so, and Cancel is all there is", async ({ page }) => {
  await start(page, { copyable_projects: { needs_permission: false, projects: [] } });
  await openFromPalette(page);
  await expect(dialog(page).getByText("You have no open GitHub Projects.")).toBeVisible();
  await expect(copyButton(page)).toHaveCount(0);
  await expect(dialog(page).getByRole("button", { name: "Cancel" })).toBeVisible();
});

test("a list of Projects that fails says why and tries again", async ({ page }) => {
  await start(page, { copyable_projects: refused("github", "GitHub could not be reached.") });
  await openFromPalette(page);
  await expect(dialog(page).getByRole("alert")).toContainText("GitHub could not be reached.");
  await answer(page, "copyable_projects", { needs_permission: false, projects: [ROADMAP] });
  await dialog(page).getByRole("button", { name: "Try again" }).click();
  await expect(copyButton(page)).toHaveText("Copy to 42 issues");
});

test("it says it is reading the Project, then shows four lines with their counts and field names", async ({ page }) => {
  await start(page, { preview_planning_copy: deferred("preview") });
  await openFromPalette(page);
  await expect(dialog(page).getByText("Reading the Project…")).toBeVisible();
  await settle(page, "preview", plan());
  await expect(dialog(page).getByText("Reading the Project…")).toHaveCount(0);
  const lines = dialog(page).locator(".project-copy-kind");
  await expect(lines).toHaveText(["Status20", "Priority15", "Milestone from “Sprint”2", "Estimate from “Size”5"]);
  for (const name of [/^Status/, /^Priority/, /^Milestone/, /^Estimate/]) await expect(kind(page, name)).toBeChecked();
  await expect(dialog(page).getByText("Your GitHub Project stays as it is.")).toBeVisible();
});

test("a kind the Project lacks, or with nothing to copy, is dim, unchecked, and does nothing", async ({ page }) => {
  await start(page, {
    preview_planning_copy: plan({ used: { ...USED, priority: null }, priority: 0, milestone: 0, issues_changed: 25 }),
  });
  await openFromPalette(page);
  for (const name of [/^Priority/, /^Milestone/]) {
    await expect(kind(page, name)).not.toBeChecked();
    await expect(kind(page, name)).toHaveAttribute("aria-disabled", "true");
  }
  await expect(dialog(page).locator(".project-copy-kind[data-state=empty]")).toHaveCount(2);
  await expect(dialog(page).locator(".project-copy-kind[data-state=empty]").first()).toContainText("nothing to copy");
  await kind(page, /^Priority/).click({ force: true });
  await expect(kind(page, /^Priority/)).not.toBeChecked();
  expect(await previews(page)).toHaveLength(1);
});

test("a kind turned off keeps its line, can be turned on again, and each change sends the exact choices", async ({ page }) => {
  await start(page);
  await openFromPalette(page);
  await expect(copyButton(page)).toBeVisible();
  await answer(page, "preview_planning_copy", plan({ priority: 0, issues_changed: 27 }));
  await kind(page, /^Priority/).click();
  await expect(copyButton(page)).toHaveText("Copy to 27 issues");
  await expect(kind(page, /^Priority/)).not.toBeChecked();
  await expect(kind(page, /^Priority/)).not.toHaveAttribute("aria-disabled", "true");
  expect((await previews(page)).at(-1)).toEqual({ projectId: "PVT_1", choices: { ...ALL_ON, priority: false }, refresh: false });

  await answer(page, "preview_planning_copy", plan());
  await page.keyboard.press("Space");
  await expect(kind(page, /^Priority/)).toBeChecked();
  await expect(copyButton(page)).toHaveText("Copy to 42 issues");
  expect((await previews(page)).at(-1)).toEqual({ projectId: "PVT_1", choices: ALL_ON, refresh: false });
  expect(await previews(page)).toHaveLength(3);
});

const UNMATCHED = [
  { reason: { kind: "status_unmatched", option_id: "O_blocked", option: "Blocked" }, count: 6 },
  { reason: { kind: "status_unmatched", option_id: "O_review", option: "Review" }, count: 1 },
];

test("statuses with no match are listed with a select: Leave out first, then the statuses that do not close an issue", async ({ page }) => {
  await start(page, { preview_planning_copy: plan({ left_out: UNMATCHED }) }, ["acme/api", "kuxyy/notes"]);
  await openFromPalette(page);
  const section = dialog(page).getByRole("region", { name: "These statuses have no match" });
  await expect(section.getByText("“Blocked”, 6 issues")).toBeVisible();
  await expect(section.getByText("“Review”, 1 issue")).toBeVisible();
  const blocked = section.getByRole("combobox", { name: "Where “Blocked” goes" });
  await expect(blocked).toContainText("Leave out");
  // Two repositories with different statuses: each one's, once, none that closes an issue.
  await expectOptions(blocked, ["Leave out", "Backlog", "In progress", "In review", "Todo"]);
});

test("pointing an unmatched status sends it, keeps its line, and Leave out takes it back", async ({ page }) => {
  await start(page, { preview_planning_copy: plan({ left_out: UNMATCHED }) });
  await openFromPalette(page);
  const blocked = dialog(page).getByRole("combobox", { name: "Where “Blocked” goes" });
  // The engine now matches it, so the plan no longer lists it.
  await answer(page, "preview_planning_copy", plan({ status: 26, issues_changed: 48, left_out: [UNMATCHED[1]] }));
  await pickOption(blocked, "In progress");
  await expect(copyButton(page)).toHaveText("Copy to 48 issues");
  await expect(blocked).toContainText("In progress");
  await expect(dialog(page).getByText("“Blocked”, 6 issues")).toBeVisible();
  expect((await previews(page)).at(-1)).toEqual({
    projectId: "PVT_1",
    choices: { ...ALL_ON, status_options: [{ option_id: "O_blocked", native: "In progress" }] },
    refresh: false,
  });
  await answer(page, "preview_planning_copy", plan({ left_out: UNMATCHED }));
  await pickOption(blocked, "Leave out");
  await expect(copyButton(page)).toHaveText("Copy to 42 issues");
  expect((await previews(page)).at(-1)).toEqual({ projectId: "PVT_1", choices: ALL_ON, refresh: false });
});

test("with Status turned off there is no question about statuses", async ({ page }) => {
  await start(page, { preview_planning_copy: plan({ left_out: UNMATCHED }) });
  await openFromPalette(page);
  await expect(dialog(page).getByRole("region", { name: "These statuses have no match" })).toBeVisible();
  await answer(page, "preview_planning_copy", plan({ status: 0, issues_changed: 22 }));
  await kind(page, /^Status/).click();
  await expect(copyButton(page)).toHaveText("Copy to 22 issues");
  await expect(dialog(page).getByRole("region", { name: "These statuses have no match" })).toHaveCount(0);
});

const LEFT_OUT = [
  { reason: NOT.not_chosen("acme/docs"), count: 14 },
  { reason: { kind: "issue_closed" }, count: 9 },
  { reason: { kind: "already_planned", field: "Status" }, count: 5 },
  { reason: { kind: "would_close", option: "Done" }, count: 3 },
  { reason: { kind: "no_milestone", title: "v3", repo: "acme/api" }, count: 2 },
];

test("what stays out is closed with the total, and opens to one line per reason", async ({ page }) => {
  await start(page, { preview_planning_copy: plan({ left_out: LEFT_OUT }) });
  await openFromPalette(page);
  const out = dialog(page).locator(".project-copy-out");
  await expect(out.locator("summary")).toHaveText("What stays out 33");
  await expect(out).not.toHaveAttribute("open");
  await out.locator("summary").focus();
  await page.keyboard.press("Enter");
  await expect(out.locator("li")).toHaveText([
    "Not chosen in Sources: acme/docs14",
    "Closed issues9",
    "Already planned in pard5",
    "Done in the Project, still open on GitHub3",
    "No milestone “v3” in acme/api2",
  ]);
});

test("more than eight reasons show eight lines and say how many more", async ({ page }) => {
  const many = Array.from({ length: 11 }, (_, i) => ({ reason: NOT.not_chosen(`acme/r${i}`), count: 20 - i }));
  await start(page, { preview_planning_copy: plan({ left_out: many }) });
  await openFromPalette(page);
  await dialog(page).locator(".project-copy-out summary").click();
  await expect(dialog(page).locator(".project-copy-out li")).toHaveCount(8);
  await expect(dialog(page).getByText("and 3 more")).toBeVisible();
});

test("Open Sources, beside the repositories that are not chosen, goes to Sources", async ({ page }) => {
  await start(page, { preview_planning_copy: plan({ left_out: LEFT_OUT }) });
  await openFromPalette(page);
  await dialog(page).locator(".project-copy-out summary").click();
  await dialog(page).getByRole("button", { name: "Open Sources" }).click();
  await expect(dialog(page)).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "Sources" })).toBeVisible();
});

test("with nothing left out there is no list, and with nothing to copy the button says so and does nothing", async ({ page }) => {
  await start(page, { preview_planning_copy: plan({ status: 0, priority: 0, milestone: 0, effort: 0, issues_changed: 0 }) });
  await openFromPalette(page);
  await expect(dialog(page).locator(".project-copy-out")).toHaveCount(0);
  await expect(copyButton(page)).toHaveText("Nothing to copy");
  await expect(copyButton(page)).toBeDisabled();
});

test("a late answer to an older question is dropped, and the old numbers wait dimmed", async ({ page }) => {
  await start(page);
  await openFromPalette(page);
  await expect(copyButton(page)).toHaveText("Copy to 42 issues");
  await answer(page, "preview_planning_copy", deferred("slow"));
  await kind(page, /^Priority/).click();
  await expect(dialog(page).locator(".project-copy-plan")).toHaveAttribute("data-aged", "true");
  await expect(copyButton(page)).toBeDisabled();
  await kind(page, /^Priority/).click();
  expect(await waiting(page, "slow")).toBe(2);
  // The newer question answers first; the older one arrives late and is dropped.
  await answer(page, "preview_planning_copy", plan({ issues_changed: 50 }));
  await settle(page, "slow", plan({ issues_changed: 7 }));
  await expect(copyButton(page)).toHaveText("Copy to 7 issues");
});

test("a late answer is dropped when the newer one has answered", async ({ page }) => {
  await start(page);
  await openFromPalette(page);
  await expect(copyButton(page)).toBeVisible();
  await answer(page, "preview_planning_copy", deferred("first"));
  await kind(page, /^Priority/).click();
  await answer(page, "preview_planning_copy", plan({ issues_changed: 11 }));
  await kind(page, /^Priority/).click();
  await expect(copyButton(page)).toHaveText("Copy to 11 issues");
  await settle(page, "first", plan({ issues_changed: 99 }));
  await expect(copyButton(page)).toHaveText("Copy to 11 issues");
});

test("copying sends the exact payload, says how many issues, and Close ends it", async ({ page }) => {
  await start(page, { copy_planning: deferred("copy") });
  await openFromPalette(page);
  await kind(page, /^Estimate/).click();
  await expect(kind(page, /^Estimate/)).not.toBeChecked();
  await copyButton(page).click();
  await expect(copyButton(page)).toHaveAttribute("aria-busy", "true");
  expect((await calls(page, "copy_planning")).map((c) => c.args)).toEqual([
    { projectId: "PVT_1", choices: { ...ALL_ON, estimate: false } },
  ]);
  // A second press while it goes sends nothing more.
  await copyButton(page).click({ force: true });
  await settle(page, "copy", 42);
  await expect(dialog(page).getByText("Copying to 42 issues. They show in the list right away.")).toBeVisible();
  const close = dialog(page).getByRole("button", { name: "Close" });
  await expect(close).toBeFocused();
  expect(await calls(page, "copy_planning")).toHaveLength(1);
  await close.click();
  await expect(dialog(page)).toHaveCount(0);
});

test("one issue is said in the singular", async ({ page }) => {
  await start(page, { copy_planning: 1, preview_planning_copy: plan({ issues_changed: 1 }) });
  await openFromPalette(page);
  await expect(copyButton(page)).toHaveText("Copy to 1 issue");
  await copyButton(page).click();
  await expect(dialog(page).getByText("Copying to 1 issue. It shows in the list right away.")).toBeVisible();
});

test("a refusal stays in the dialog with its message, and the button is there again", async ({ page }) => {
  await start(page, { copy_planning: refused("queue", "The change could not be queued.") });
  await openFromPalette(page);
  await copyButton(page).click();
  await expect(dialog(page).getByRole("alert")).toHaveText("The change could not be queued.");
  await expect(copyButton(page)).toBeEnabled();
  await answer(page, "copy_planning", 42);
  await copyButton(page).click();
  await expect(dialog(page).getByText(/^Copying to 42 issues/)).toBeVisible();
});

test("a copy told it needs the permission goes back to asking for it", async ({ page }) => {
  await start(page, { copy_planning: refused("needs-permission", "pard needs permission to read your GitHub Projects") });
  await openFromPalette(page);
  await copyButton(page).click();
  await expect(dialog(page).getByRole("button", { name: "Allow on GitHub" })).toBeVisible();
});

test("a preview that fails says why and Try again reads the Project again", async ({ page }) => {
  await start(page, { preview_planning_copy: refused("github", "GitHub could not be reached.") });
  await openFromPalette(page);
  await expect(dialog(page).getByRole("alert")).toHaveText("GitHub could not be reached.");
  await answer(page, "preview_planning_copy", plan());
  // Pressed, it goes away; the focus stays in the dialog, so Esc still works.
  await answer(page, "preview_planning_copy", deferred("again"));
  await dialog(page).getByRole("button", { name: "Try again" }).click();
  await expect(dialog(page).getByRole("button", { name: "Cancel" })).toBeFocused();
  await settle(page, "again", plan());
  await expect(copyButton(page)).toHaveText("Copy to 42 issues");
  expect((await previews(page)).map((p) => (p as { refresh: boolean }).refresh)).toEqual([true, true]);
});

test("a preview told it needs the permission asks for it", async ({ page }) => {
  await start(page, { preview_planning_copy: refused("needs-permission", "pard needs permission to read your GitHub Projects") });
  await openFromPalette(page);
  await expect(dialog(page).getByRole("button", { name: "Allow on GitHub" })).toBeVisible();
});

test("each opening reads the Project again, and the next preview does not", async ({ page }) => {
  await start(page);
  await openFromPalette(page);
  await expect(copyButton(page)).toBeVisible();
  await kind(page, /^Priority/).click();
  await page.keyboard.press("Escape");
  await openFromPalette(page);
  await expect(copyButton(page)).toBeVisible();
  expect((await previews(page)).map((p) => (p as { refresh: boolean }).refresh)).toEqual([true, false, true]);
});

test("Tab stays inside the dialog, in both directions, and Esc closes it giving the focus back", async ({ page }) => {
  await start(page, { preview_planning_copy: plan({ left_out: UNMATCHED }) });
  await openFromPalette(page);
  await expect(copyButton(page)).toBeVisible();
  await copyButton(page).focus();
  await page.keyboard.press("Tab");
  await expect(kind(page, /^Status/)).toBeFocused();
  await page.keyboard.press("Shift+Tab");
  await expect(copyButton(page)).toBeFocused();
  for (let i = 0; i < 12; i++) {
    await page.keyboard.press("Tab");
    expect(await dialog(page).evaluate((d) => d.contains(document.activeElement))).toBe(true);
  }
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
});

test("everything works by keyboard: the kinds with Space, the select with arrows, the copy with Enter", async ({ page }) => {
  await start(page, { preview_planning_copy: plan({ left_out: UNMATCHED }) });
  await openFromPalette(page);
  await expect(kind(page, /^Status/)).toBeFocused();
  await answer(page, "preview_planning_copy", plan({ priority: 0, issues_changed: 27, left_out: UNMATCHED }));
  await page.keyboard.press("Tab");
  await expect(kind(page, /^Priority/)).toBeFocused();
  await page.keyboard.press("Space");
  await expect(copyButton(page)).toHaveText("Copy to 27 issues");
  await copyButton(page).focus();
  await page.keyboard.press("Enter");
  await expect(dialog(page).getByText("Copying to 42 issues. They show in the list right away.")).toBeVisible();
  await expect(dialog(page).getByRole("button", { name: "Close" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toHaveCount(0);
});

test("it opens a second time from clean: nothing of the last opening stays", async ({ page }) => {
  await start(page, { preview_planning_copy: plan({ left_out: UNMATCHED }) });
  await openFromPalette(page);
  await kind(page, /^Priority/).click();
  await pickOption(dialog(page).getByRole("combobox", { name: "Where “Blocked” goes" }), "Backlog");
  await page.keyboard.press("Escape");
  await openFromPalette(page);
  await expect(kind(page, /^Priority/)).toBeChecked();
  await expect(copyButton(page)).toBeVisible();
  expect((await previews(page)).at(-1)).toEqual({ projectId: "PVT_1", choices: ALL_ON, refresh: true });
  await openSelect(dialog(page).getByRole("combobox", { name: "Where “Blocked” goes" }));
});

test("closed while GitHub still answers, the next opening never shows the old answer", async ({ page }) => {
  // The code: it comes after the dialog closed, so the wait for GitHub is cancelled.
  await start(page, { copyable_projects: { needs_permission: true, projects: [] }, allow_project_access: deferred("code") });
  await openFromPalette(page);
  await dialog(page).getByRole("button", { name: "Allow on GitHub" }).click();
  await page.keyboard.press("Escape");
  await settle(page, "code", CODE);
  await expect.poll(async () => (await calls(page, "cancel_project_access")).length).toBe(1);

  // The list: an old one that arrives late reads no Project.
  await answer(page, "copyable_projects", deferred("list"));
  await openFromPalette(page);
  await page.keyboard.press("Escape");
  await settle(page, "list", { needs_permission: false, projects: [ROADMAP] });
  expect(await previews(page)).toHaveLength(0);

  // The copy: its end says nothing in a dialog opened again meanwhile.
  await answer(page, "copyable_projects", { needs_permission: false, projects: [ROADMAP] });
  await answer(page, "copy_planning", deferred("copy"));
  await openFromPalette(page);
  await copyButton(page).click();
  await page.keyboard.press("Escape");
  await openFromPalette(page);
  await expect(copyButton(page)).toHaveText("Copy to 42 issues");
  await settle(page, "copy", 42);
  await expect(copyButton(page)).toBeEnabled();
  await expect(dialog(page).getByRole("button", { name: "Close" })).toHaveCount(0);
});

test("the focus ring and the selects have room: nothing is cut at the edge or glued together", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await start(page, { preview_planning_copy: plan({ left_out: UNMATCHED }) });
  await openFromPalette(page);
  await expect(kind(page, /^Status/)).toBeFocused();
  const box = (l: ReturnType<typeof kind>) => l.evaluate((el) => el.getBoundingClientRect().toJSON() as DOMRect);
  const area = await box(dialog(page).locator(".project-copy-plan"));
  const first = await box(kind(page, /^Status/));
  expect(first.x - area.x).toBeGreaterThanOrEqual(4);
  expect(first.y - area.y).toBeGreaterThanOrEqual(4);
  const selects = dialog(page).locator(".project-copy-native");
  expect(await selects.count()).toBeGreaterThan(1);
  const [a, b] = [await box(selects.nth(0)), await box(selects.nth(1))];
  expect(b.y - (a.y + a.height)).toBeGreaterThanOrEqual(8);
});
