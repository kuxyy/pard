import { expect, test, type Page } from "@playwright/test";
import { answer, calls, EMPTY_SNAPSHOT, emit, failure, issueView, milestoneView, mockIpc, PARD_PLANNING, pardProjectView, plannedView, planningView, snap, tokenRgb } from "./tauri-mock.ts";
import { settled } from "./motion.ts";
import { pickOption } from "./select.ts";

// E edits an issue's title and description, Shift+C closes or reopens it, and C creates one
// (docs/prd.md › Keyboard). Everything shows at once and the engine sends
// it in the background (ADR-0005).

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

function withSnapshot(page: Page, snapshot: unknown, repos = ["kuxyy/pard"]) {
  return mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos },
    available_sources: { repos: [] },
    set_sources: null,
    sign_out: null,
    snapshot,
    fetch: EMPTY_SNAPSHOT,
  });
}

const SMALL = {
  ...EMPTY_SNAPSHOT,
  issues: [
    { ...plannedView(1, "Fix the sync loop", { status: ["Todo", "Planned"], priority: "P1" }), body: "Steps to reproduce" },
    plannedView(2, "Write the list docs", { status: ["Todo", "Planned"] }),
  ],
  planning: [PARD_PLANNING],
  milestones: [milestoneView("kuxyy/pard", 1, "v1", "2999-01-01")],
};

/** A repository whose owner turned on nothing: no priority, no estimate, two statuses. */
const NOTES = planningView("kuxyy/notes", { statuses: [["Backlog", "Backlog"], ["Done", "Completed"]], priority: null, effort: null });

const issues = (page: Page) => page.getByRole("listbox", { name: "Issues" });
const selected = (page: Page) => issues(page).locator('[role="option"][aria-selected="true"]');
const row = (page: Page, key: string) => issues(page).locator(`[data-key="${key}"]`);
const detail = (page: Page) => page.locator(".issue-detail");
const editor = (page: Page) => page.getByRole("form", { name: /^Edit / });
const form = (page: Page) => page.getByRole("dialog", { name: "New issue" });

async function focusRow(page: Page, n: number) {
  await expect(issues(page)).toBeVisible();
  await row(page, `kuxyy/pard#${n}`).click();
  await expect(selected(page)).toHaveAttribute("data-key", `kuxyy/pard#${n}`);
}

test("E on the list opens the issue to edit; Ctrl+Enter saves and the new title shows at once", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await focusRow(page, 1);

  await page.keyboard.press("e");

  await expect(detail(page)).toBeVisible();
  await expect(editor(page)).toHaveAttribute("aria-label", "Edit kuxyy/pard#1");
  const title = editor(page).getByRole("textbox", { name: "Title" });
  await expect(title).toBeFocused();
  await expect(title).toHaveValue("Fix the sync loop");
  await expect(editor(page).getByRole("textbox", { name: "Description" })).toHaveText("Steps to reproduce", { useInnerText: true });
  await snap(page, "test-results/issue-edit.png");

  await page.keyboard.press("End");
  await page.keyboard.type(" for good");
  // Enter goes on to the description.
  await page.keyboard.press("Enter");
  await page.keyboard.press("End");
  await page.keyboard.type("\n\nIt stops after an hour.");
  await page.keyboard.press("Control+Enter");

  await expect(editor(page)).toHaveCount(0);
  await expect(detail(page).getByRole("heading", { level: 1 })).toHaveText("Fix the sync loop for good");
  await expect(detail(page).getByRole("status")).toHaveText("Saving to GitHub…");
  await expect(detail(page).locator(".detail-main")).toBeFocused();
  expect(await calls(page, "edit_issue")).toEqual([
    {
      cmd: "edit_issue",
      args: { issueId: "I_1", title: "Fix the sync loop for good", body: "Steps to reproduce\n\nIt stops after an hour." },
    },
  ]);
  await snap(page, "test-results/issue-edit-pending.png");

  // The keys are the detail's again: Esc goes back to the list, where the row shows it too.
  await page.keyboard.press("Escape");
  await expect(selected(page)).toHaveAttribute("aria-label", "kuxyy/pard#1 Fix the sync loop for good");
  await expect(selected(page).locator(".write-mark.sending")).toBeVisible();
});

test("only the changed text is sent, and saving no change sends nothing", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await focusRow(page, 1);
  await page.keyboard.press("Enter");
  await page.keyboard.press("e");
  await page.keyboard.press("Control+Enter");
  await expect(editor(page)).toHaveCount(0);
  expect(await calls(page, "edit_issue")).toEqual([]);

  await page.keyboard.press("e");
  await page.keyboard.press("Enter");
  await page.keyboard.type("More. ");
  await page.keyboard.press("Control+Enter");
  expect((await calls(page, "edit_issue")).map((c) => c.args)).toEqual([
    { issueId: "I_1", title: null, body: "More. Steps to reproduce" },
  ]);
});

test("Esc leaves the editor at once when nothing changed, and asks first when it would drop text", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await focusRow(page, 1);
  await page.keyboard.press("Enter");

  await page.keyboard.press("e");
  await page.keyboard.press("Escape");
  await expect(editor(page)).toHaveCount(0);
  await expect(detail(page)).toBeVisible();

  await page.keyboard.press("e");
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.type("Another title");
  await page.keyboard.press("Escape");
  const ask = page.getByRole("alertdialog", { name: "Discard your changes?" });
  await expect(ask).toBeVisible();
  await expect(ask.getByRole("button", { name: /Discard/ })).toBeFocused();
  await snap(page, "test-results/issue-edit-discard.png");

  // Esc goes back to the text, and the detail behind stays open.
  await page.keyboard.press("Escape");
  await expect(ask).toHaveCount(0);
  await expect(editor(page).getByRole("textbox", { name: "Title" })).toBeFocused();
  await expect(editor(page).getByRole("textbox", { name: "Title" })).toHaveValue("Another title");

  // Enter discards.
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(editor(page)).toHaveCount(0);
  await expect(detail(page).getByRole("heading", { level: 1 })).toHaveText("Fix the sync loop");
  expect(await calls(page, "edit_issue")).toEqual([]);
});

test("an edit GitHub refuses goes back to GitHub's text and says why", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await focusRow(page, 1);
  await page.keyboard.press("Enter");
  await page.keyboard.press("e");
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.type("Renamed");
  await page.keyboard.press("Control+Enter");
  await expect(detail(page).getByRole("heading", { level: 1 })).toHaveText("Renamed");

  const refused = { ...SMALL.issues[0], write: { state: "Rejected", reason: "Issue is locked" } };
  await answer(page, "fetch", { issues: [refused] });
  await emit(page, "changed", { entity: "Issues", ids: ["I_1"] });

  await expect(detail(page).getByRole("heading", { level: 1 })).toHaveText("Fix the sync loop");
  await expect(detail(page).getByRole("alert")).toHaveText("GitHub refused the change: Issue is locked");
});

test("Shift+C closes the open issue and again reopens it; C alone never does", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await focusRow(page, 1);
  await page.keyboard.press("Enter");

  await page.keyboard.press("Shift+C");
  await expect(detail(page).locator(".state-badge")).toHaveText("Closed");
  await expect(detail(page).getByRole("button", { name: /Reopen issue/ })).toBeVisible();
  await snap(page, "test-results/issue-closed.png");
  await page.keyboard.press("Shift+C");
  await expect(detail(page).locator(".state-badge")).toHaveText("Open");
  expect((await calls(page, "set_issue_state")).map((c) => c.args)).toEqual([
    { issueId: "I_1", issueState: "Closed" },
    { issueId: "I_1", issueState: "Open" },
  ]);

  // The button does the same.
  await detail(page).getByRole("button", { name: /Close issue/ }).click();
  await expect(detail(page).locator(".state-badge")).toHaveText("Closed");
  expect(await calls(page, "set_issue_state")).toHaveLength(3);

  // C alone, Caps Lock or not, opens the new-issue form and leaves the state alone.
  await detail(page).locator(".detail-main").focus();
  await page.keyboard.press("c");
  await expect(form(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(form(page)).toHaveCount(0);
  await expect(detail(page).locator(".state-badge")).toHaveText("Closed");
  expect(await calls(page, "set_issue_state")).toHaveLength(3);
});

test("C opens the new-issue form with Backlog shown and nothing picked; Ctrl+Enter creates it at once", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await expect(issues(page)).toBeVisible();

  await page.keyboard.press("c");

  await expect(form(page)).toBeVisible();
  await expect(form(page).getByRole("textbox", { name: "Title" })).toBeFocused();
  await expect(form(page).getByRole("combobox", { name: "Repository" })).toHaveAttribute("data-value", "kuxyy/pard");
  // Backlog is what GitHub gives; it is shown, and sent only when picked.
  await expect(form(page).getByRole("combobox", { name: "Status" })).toHaveText("Backlog");
  await expect(form(page).getByRole("combobox", { name: "Priority" })).toHaveText("No priority");
  await expect(form(page).getByRole("combobox", { name: "Estimate" })).toHaveText("No estimate");
  await expect(form(page).getByRole("combobox", { name: "Milestone" })).toHaveText("No milestone");
  // A dialog over the dimmed page, entering with the shared dialog motion.
  await expect(page.locator(".dialog-backdrop > .scrim")).toHaveCSS("background-color", await tokenRgb(page, "--overlay"));
  await expect(form(page)).toHaveClass(/(^| )dialog( |$)/);
  await settled(form(page));
  await snap(page, "test-results/new-issue.png");

  await page.keyboard.type("Crash on start");
  await page.keyboard.press("Tab");
  await page.keyboard.type("Steps");
  await form(page).getByRole("textbox", { name: "Description" }).focus();
  await page.keyboard.press("Control+Enter");

  await expect(form(page)).toHaveCount(0);
  const created = issues(page).locator('[data-key^="kuxyy/pard#new-"]');
  await expect(created).toHaveCount(1);
  await expect(created.locator(".issue-number")).toHaveText("pard#new");
  await expect(created.locator(".write-mark.sending")).toBeVisible();
  await expect(created).toHaveAttribute("aria-selected", "true");
  await expect(issues(page)).toBeFocused();
  await snap(page, "test-results/new-issue-pending.png");
  const [call] = await calls(page, "create_issue");
  const args = call?.args as Record<string, unknown>;
  expect(String(args.temporaryId)).toMatch(/^new-[0-9a-f-]{36}$/);
  // Nothing picked: nothing sent but the text, so GitHub answers Backlog on its own.
  expect(args).toEqual({
    temporaryId: args.temporaryId,
    repo: "kuxyy/pard",
    title: "Crash on start",
    body: "Steps",
    planning: { status: null, priority: null, effort: null, milestone: null },
    labels: [],
    replaces: null,
  });
  expect(await created.getAttribute("data-key")).toBe(`kuxyy/pard#${String(args.temporaryId)}`);

  // GitHub answers: the issue takes its number, and keeps the focus.
  const temporary = String(args.temporaryId);
  await emit(page, "issue-created", { temporary_id: temporary, node_id: "I_3" });
  await answer(page, "fetch", { ...EMPTY_SNAPSHOT, issues: [issueView(3, "Crash on start")] });
  await emit(page, "changed", { entity: "Issues", ids: [temporary, "I_3"] });
  await expect(issues(page).locator('[data-key^="kuxyy/pard#new-"]')).toHaveCount(0);
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#3");
});

test("a new issue with everything picked shows its picks at once and sends them exactly", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await expect(issues(page)).toBeVisible();
  await answer(page, "repo_issue_options", [{ repo: "kuxyy/pard", labels: [{ name: "bug", color: "d73a4a" }], assignees: [] }]);
  await page.keyboard.press("c");
  await page.keyboard.type("Everything picked");
  await pickOption(form(page).getByRole("combobox", { name: "Status" }), "In progress");
  await pickOption(form(page).getByRole("combobox", { name: "Priority" }), "P0");
  await pickOption(form(page).getByRole("combobox", { name: "Estimate" }), "M");
  await pickOption(form(page).getByRole("combobox", { name: "Milestone" }), "v1");
  await pickOption(form(page).getByRole("combobox", { name: "Add label" }), "bug");
  await expect(form(page).getByRole("button", { name: "Remove label bug" })).toBeVisible();
  await snap(page, "test-results/new-issue-all-picked.png");
  await form(page).getByRole("textbox", { name: "Title" }).focus();
  await page.keyboard.press("Control+Enter");

  const created = issues(page).locator('[data-key^="kuxyy/pard#new-"]');
  await expect(created).toHaveAttribute("aria-description", /In progress/);
  await expect(created.getByLabel("P0")).toBeVisible();
  await expect(created.locator(".row-label")).toHaveText(["bug"]);
  const [call] = await calls(page, "create_issue");
  expect(call?.args).toMatchObject({
    repo: "kuxyy/pard",
    title: "Everything picked",
    planning: { status: "In progress", priority: "P0", effort: "M", milestone: "v1" },
    labels: ["bug"],
    replaces: null,
  });
});

test("from a pard project with a label source the label starts picked, and removing it says the issue leaves the project", async ({ page }) => {
  await withSnapshot(page, {
    ...SMALL,
    pard_projects: [pardProjectView("pp_bugs", "Pard bugs", [["kuxyy/pard", "bug"]])],
  });
  await page.goto("/");
  await expect(issues(page)).toBeVisible();
  await answer(page, "repo_issue_options", [{ repo: "kuxyy/pard", labels: [{ name: "bug", color: "d73a4a" }, { name: "ui", color: "0075ca" }], assignees: [] }]);
  await page.keyboard.press("c");
  await expect(form(page).getByRole("button", { name: "Remove label bug" })).toBeVisible();
  await expect(form(page)).toContainText("In Pard bugs.");
  await page.keyboard.type("A bug");
  await form(page).getByRole("button", { name: "Remove label bug" }).click();
  await expect(form(page)).toContainText("Without “bug” this issue will not show in Pard bugs.");
  await form(page).getByRole("textbox", { name: "Title" }).focus();
  await page.keyboard.press("Control+Enter");
  const [call] = await calls(page, "create_issue");
  expect(call?.args).toMatchObject({ repo: "kuxyy/pard", title: "A bug", labels: [] });

  // Made with the label, it goes out with it.
  await page.keyboard.press("c");
  await page.keyboard.type("Another bug");
  await page.keyboard.press("Control+Enter");
  expect((await calls(page, "create_issue"))[1]?.args).toMatchObject({ title: "Another bug", labels: ["bug"] });
});

test("a new issue open in the detail stays open under its number when GitHub answers", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await expect(issues(page)).toBeVisible();
  await page.keyboard.press("c");
  await page.keyboard.type("Crash on start");
  await page.keyboard.press("Control+Enter");
  await issues(page).locator('[data-key^="kuxyy/pard#new-"]').dblclick();
  await expect(detail(page)).toHaveAttribute("aria-label", /^Issue kuxyy\/pard#new-/);
  // Not on GitHub yet: E says so instead of editing.
  await page.keyboard.press("e");
  await expect(page.locator(".field-note")).toHaveText(/not on GitHub yet/);
  await expect(editor(page)).toHaveCount(0);

  const temporary = String(((await calls(page, "create_issue"))[0]?.args as Record<string, unknown>).temporaryId);
  await emit(page, "issue-created", { temporary_id: temporary, node_id: "I_3" });
  await answer(page, "fetch", { ...EMPTY_SNAPSHOT, issues: [issueView(3, "Crash on start")] });
  await emit(page, "changed", { entity: "Issues", ids: [temporary, "I_3"] });

  await expect(detail(page)).toHaveAttribute("aria-label", "Issue kuxyy/pard#3");
});

test("the form asks before dropping typed text, needs a title, and keeps the picks a repository also offers", async ({ page }) => {
  await withSnapshot(page, { ...SMALL, planning: [PARD_PLANNING, NOTES] }, ["kuxyy/pard", "kuxyy/notes"]);
  await page.goto("/");
  await expect(issues(page)).toBeVisible();

  // Nothing typed: Esc leaves at once.
  await page.keyboard.press("c");
  await page.keyboard.press("Escape");
  await expect(form(page)).toHaveCount(0);
  await expect(issues(page)).toBeFocused();

  await page.keyboard.press("c");
  await page.keyboard.press("Control+Enter");
  await expect(form(page).getByRole("alert")).toHaveText("An issue needs a title.");
  await page.keyboard.press("Tab");
  await page.keyboard.type("Only a body");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("alertdialog", { name: "Discard this issue?" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(form(page).getByRole("textbox", { name: "Description" })).toBeFocused();

  // Picks that the other repository also has stay; the others go, and the fields it lacks leave.
  await pickOption(form(page).getByRole("combobox", { name: "Status" }), "Done");
  await pickOption(form(page).getByRole("combobox", { name: "Priority" }), "P0");
  await pickOption(form(page).getByRole("combobox", { name: "Repository" }), "kuxyy/notes");
  await expect(form(page).getByRole("combobox", { name: "Status" })).toHaveText("Done");
  await expect(form(page).getByRole("combobox", { name: "Priority" })).toHaveCount(0);
  await expect(form(page).getByRole("combobox", { name: "Estimate" })).toHaveCount(0);
  await snap(page, "test-results/new-issue-other-repo.png");
  await form(page).getByRole("textbox", { name: "Title" }).fill("Notes issue");
  await page.keyboard.press("Control+Enter");
  expect((await calls(page, "create_issue")).map((c) => (c.args as Record<string, unknown>).planning)).toEqual([
    { status: "Done", priority: null, effort: null, milestone: null },
  ]);
});

test("the form starts on the last repository used", async ({ page }) => {
  await withSnapshot(page, { ...SMALL, planning: [PARD_PLANNING, NOTES] }, ["kuxyy/pard", "kuxyy/notes"]);
  await page.addInitScript(() => {
    window.__pardMock.answers.last_issue_repo = "kuxyy/notes";
  });
  await page.goto("/");
  await expect(issues(page)).toBeVisible();
  await page.keyboard.press("c");
  await expect(form(page).getByRole("combobox", { name: "Repository" })).toHaveAttribute("data-value", "kuxyy/notes");
});

test("C from the detail isolates shortcuts and Esc returns to the detail; IPC create_issue refusal keeps the form", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await page.keyboard.press("Enter");
  await expect(detail(page)).toHaveAttribute("aria-label", "Issue kuxyy/pard#1");

  // Open new-issue form from detail; background shortcuts must not navigate away.
  await page.keyboard.press("c");
  await expect(form(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(form(page)).toHaveCount(0);
  await expect(detail(page)).toHaveAttribute("aria-label", "Issue kuxyy/pard#1");

  // Reopen and fail create_issue at IPC: status note is shown and the detail stays intact behind it.
  await answer(page, "create_issue", failure("disk full"));
  await page.keyboard.press("c");
  await form(page).getByRole("textbox", { name: "Title" }).fill("Will fail IPC");
  await page.keyboard.press("Control+Enter");
  await expect(page.getByRole("status")).toContainText("disk full");
  await expect(detail(page)).toHaveAttribute("aria-label", "Issue kuxyy/pard#1");
});

test("a new issue opened in the same frame as the last one's save keeps the focus in its title", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await focusRow(page, 1);
  await page.keyboard.press("c");
  await page.keyboard.type("First one");
  // Ctrl+Enter closes the form and C opens the next one before the next frame. The frames are held
  // back here and released after, so the order does not depend on timing: the first form's "give
  // the focus back to the list" runs once the second form is up, and must not take the focus.
  await page.evaluate(async () => {
    const held: FrameRequestCallback[] = [];
    const raf = window.requestAnimationFrame.bind(window);
    window.requestAnimationFrame = (cb) => held.push(cb);
    const send = (key: string, ctrlKey = false) =>
      (document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent("keydown", { key, ctrlKey, bubbles: true, cancelable: true }));
    send("Enter", true);
    await new Promise((r) => setTimeout(r, 20));
    send("c");
    await new Promise((r) => setTimeout(r, 20));
    window.requestAnimationFrame = raf;
    for (const cb of held) cb(performance.now());
  });
  const title = form(page).getByRole("textbox", { name: "Title" });
  await expect(title).toBeVisible();
  await expect(title).toBeFocused();
  await page.keyboard.type("Second one");
  await expect(title).toHaveValue("Second one");
});
