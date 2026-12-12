import { expect, test, type Page } from "@playwright/test";
import { answer, calls, EMPTY_SNAPSHOT, emit, failure, issueView, itemView, manySnapshot, mockIpc, ROADMAP, snap } from "./tauri-mock.ts";
import { KEY_BUDGET_MS, medianOf, timeKey } from "./timing.ts";

// E edits an issue's title and description, Shift+C closes or reopens it, and C creates one
// (docs/prd.md › Keyboard; ADR-0011 decision 5). Everything shows at once and the engine sends
// it in the background (ADR-0005).

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

function withSnapshot(page: Page, snapshot: unknown, repos = ["kuxyy/pard"]) {
  return mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos, projects: [{ id: "PVT_roadmap", title: "Roadmap" }] },
    available_sources: { repos: [], projects: [] },
    set_sources: null,
    sign_out: null,
    snapshot,
    fetch: EMPTY_SNAPSHOT,
  });
}

const SMALL = {
  issues: [
    { ...issueView(1, "Fix the sync loop"), body: "Steps to reproduce" },
    issueView(2, "Write the list docs"),
  ],
  project_items: [itemView(1, "PVT_roadmap", { Status: "Todo", Priority: "P1" }), itemView(2, "PVT_roadmap", { Status: "Todo" })],
  projects: [ROADMAP],
};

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
  await expect(editor(page).getByRole("textbox", { name: "Description" })).toHaveValue("Steps to reproduce");
  await snap(page, "test-results/issue-edit.png");

  await page.keyboard.press("End");
  await page.keyboard.type(" for good");
  await page.keyboard.press("Tab");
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
  await page.keyboard.press("Tab");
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
  await page.keyboard.type("Renamed");
  await page.keyboard.press("Control+Enter");
  await expect(detail(page).getByRole("heading", { level: 1 })).toHaveText("Renamed");

  const refused = { ...SMALL.issues[0], write: { state: "Rejected", reason: "Issue is locked" } };
  await answer(page, "fetch", { issues: [refused], project_items: [], projects: [] });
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

test("C opens the new-issue form on the Project's repository with its first status; Ctrl+Enter creates it at once", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await expect(issues(page)).toBeVisible();

  await page.keyboard.press("c");

  await expect(form(page)).toBeVisible();
  await expect(form(page).getByRole("textbox", { name: "Title" })).toBeFocused();
  await expect(form(page).getByRole("combobox", { name: "Repository" })).toHaveValue("kuxyy/pard");
  await expect(form(page).getByRole("combobox", { name: "Status" }).locator("option:checked")).toHaveText("Backlog");
  await expect(form(page).getByRole("combobox", { name: "Priority" }).locator("option:checked")).toHaveText("No priority");
  await expect(form(page)).toContainText("Goes into Roadmap.");
  await snap(page, "test-results/new-issue.png");

  await page.keyboard.type("Crash on start");
  await page.keyboard.press("Tab");
  await page.keyboard.type("Steps");
  await form(page).getByRole("combobox", { name: "Priority" }).selectOption({ label: "P0" });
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
  expect(args).toMatchObject({
    repo: "kuxyy/pard",
    title: "Crash on start",
    body: "Steps",
    project: { project_id: "PVT_roadmap", status_option_id: "PVT_roadmap_status_0", priority_option_id: "PVT_roadmap_priority_0" },
  });
  expect(await created.getAttribute("data-key")).toBe(`kuxyy/pard#${String(args.temporaryId)}`);

  // GitHub answers: the issue takes its number, and keeps the focus.
  const temporary = String(args.temporaryId);
  await emit(page, "issue-created", { temporary_id: temporary, node_id: "I_3" });
  await answer(page, "fetch", { issues: [issueView(3, "Crash on start")], project_items: [], projects: [] });
  await emit(page, "changed", { entity: "Issues", ids: [temporary, "I_3"] });
  await expect(issues(page).locator('[data-key^="kuxyy/pard#new-"]')).toHaveCount(0);
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#3");
});

test("while GitHub's Item added to project is on, an untouched status is left to GitHub and a picked one is sent", async ({ page }) => {
  const byGithub = {
    ...ROADMAP,
    status_set_by_github: true,
    github_status: "PVT_roadmap_status_1",
  };
  await withSnapshot(page, { ...SMALL, projects: [byGithub] });
  await page.goto("/");
  await expect(issues(page)).toBeVisible();

  await page.keyboard.press("c");
  await expect(form(page).getByRole("combobox", { name: "Status" }).locator("option:checked")).toHaveText("Todo");
  await page.keyboard.type("Left to GitHub");
  await page.keyboard.press("Control+Enter");
  await expect(form(page)).toHaveCount(0);

  await page.keyboard.press("c");
  await page.keyboard.type("Picked by hand");
  await form(page).getByRole("combobox", { name: "Status" }).selectOption({ label: "In progress" });
  await form(page).getByRole("textbox", { name: "Title" }).focus();
  await page.keyboard.press("Control+Enter");
  await expect(form(page)).toHaveCount(0);

  const sent = (await calls(page, "create_issue")).map((c) => (c.args as { project: { status_option_id: string | null } }).project.status_option_id);
  expect(sent).toEqual([null, "PVT_roadmap_status_2"]);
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
  await answer(page, "fetch", { issues: [issueView(3, "Crash on start")], project_items: [], projects: [] });
  await emit(page, "changed", { entity: "Issues", ids: [temporary, "I_3"] });

  await expect(detail(page)).toHaveAttribute("aria-label", "Issue kuxyy/pard#3");
});

test("the form asks before dropping typed text, needs a title, and says when no Project takes the issue", async ({ page }) => {
  await withSnapshot(page, SMALL, ["kuxyy/pard", "kuxyy/notes"]);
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

  // A repository no chosen Project links: no status or priority, and the form says so.
  await form(page).getByRole("combobox", { name: "Repository" }).selectOption("kuxyy/notes");
  await expect(form(page).getByRole("combobox", { name: "Status" })).toHaveCount(0);
  await expect(form(page)).toContainText("kuxyy/notes is in no chosen Project: the issue is created without one.");
  await snap(page, "test-results/new-issue-no-project.png");
  await form(page).getByRole("textbox", { name: "Title" }).fill("Notes issue");
  await page.keyboard.press("Control+Enter");
  expect((await calls(page, "create_issue")).map((c) => (c.args as Record<string, unknown>).project)).toEqual([null]);
});

test("the form starts on the last repository used when the Project links several", async ({ page }) => {
  await withSnapshot(page, { ...SMALL, projects: [{ ...ROADMAP, repositories: ["kuxyy/pard", "kuxyy/notes"] }] });
  await page.addInitScript(() => {
    window.__pardMock.answers.last_issue_repo = "kuxyy/notes";
  });
  await page.goto("/");
  await expect(issues(page)).toBeVisible();
  await page.keyboard.press("c");
  await expect(form(page).getByRole("combobox", { name: "Repository" })).toHaveValue("kuxyy/notes");
  await expect(form(page)).toContainText("Goes into Roadmap.");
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

test("with 2,000 issues a new issue and an edit show in under 50 ms", async ({ page }) => {
  await withSnapshot(page, manySnapshot(2000));
  await page.goto("/");
  await expect(selected(page)).toBeVisible();

  // Timed in the page: from the Ctrl+Enter keydown to the change in the DOM. Each run saves
  // another title, and creates another issue.
  await page.keyboard.press("Enter");
  const edited = await medianOf("edit with 2,000 issues, Ctrl+Enter to the new title in the DOM", async (run) => {
    const title = `Edited title ${run}`;
    await page.keyboard.press("e");
    await page.keyboard.press("Control+a");
    await page.keyboard.type(title);
    return timeKey(
      page,
      "Control+Enter",
      (title) => document.querySelector(".issue-detail h1.detail-title")?.textContent === title,
      title,
    );
  });
  expect(edited).toBeLessThan(KEY_BUDGET_MS);
  await expect(detail(page).getByRole("heading", { level: 1 })).toHaveText("Edited title 4");

  await page.keyboard.press("Escape");
  const created = await medianOf("create with 2,000 issues, Ctrl+Enter to the new row in the DOM", async (run) => {
    const title = `Brand new issue ${run}`;
    await page.keyboard.press("c");
    await page.keyboard.type(title);
    return timeKey(
      page,
      "Control+Enter",
      (title) =>
        [...document.querySelectorAll('[data-key^="kuxyy/pard#new-"]')].some((row) => row.textContent?.includes(title)),
      title,
    );
  });
  expect(created).toBeLessThan(KEY_BUDGET_MS);
  await expect(selected(page)).toHaveAttribute("data-key", /^kuxyy\/pard#new-/);
});
