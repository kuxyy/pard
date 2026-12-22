import { expect, test, type Page } from "@playwright/test";
import { calls, EMPTY_SNAPSHOT, milestoneView, mockIpc, PARD_PLANNING, pardProjectView, plannedView, savedViewView, snap } from "./tauri-mock.ts";
import { chooseView } from "./select.ts";

// Editing an issue never loses text and never traps the person (2026-12-21). The owner wiped a
// title by accident: Ctrl+Z did not bring it back, every sidebar button was dead, and the question
// that explained it was at the bottom of the page, out of sight.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };
const LONG = Array.from({ length: 60 }, (_, i) => `Paragraph ${i + 1} of a long description.`).join("\n\n");

const SNAPSHOT = {
  ...EMPTY_SNAPSHOT,
  issues: [
    { ...plannedView(1, "Fix the sync loop", { status: ["Todo", "Planned"], priority: "P1" }), body: LONG },
    { ...plannedView(2, "Write the list docs", { status: ["Todo", "Planned"] }), body: "Short" },
  ],
  planning: [PARD_PLANNING],
  milestones: [milestoneView("kuxyy/pard", 1, "v1", "2999-01-01")],
  pard_projects: [pardProjectView("pp_1", "Core", ["kuxyy/pard"])],
  saved_views: [savedViewView("sv_1", "Urgent", { project_id: null, pinned: true })],
};

async function open(page: Page, n = 1) {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    available_sources: { repos: [] },
    set_sources: null,
    sign_out: null,
    snapshot: SNAPSHOT,
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await page.locator(".issue-row", { hasText: n === 1 ? "Fix the sync loop" : "Write the list docs" }).click();
  await page.keyboard.press("Enter");
  await expect(detail(page)).toBeVisible();
}

const detail = (page: Page) => page.locator(".issue-detail");
const main = (page: Page) => detail(page).locator(".detail-main");
const form = (page: Page) => page.getByRole("form", { name: /^Edit / });
const titleField = (page: Page) => form(page).getByRole("textbox", { name: "Title" });
const body = (page: Page) => form(page).getByRole("textbox", { name: "Description" });
const heading = (page: Page) => detail(page).getByRole("heading", { level: 1 });
const ask = (page: Page) => page.getByRole("alertdialog", { name: "Discard your changes?" });
const sidebar = (page: Page) => page.locator(".sidebar");
const inbox = (page: Page) => sidebar(page).getByRole("button", { name: "Inbox" });
const pageTitle = (page: Page) => page.getByRole("heading", { level: 1 });
const edits = async (page: Page) => (await calls(page, "edit_issue")).map((c) => c.args);

test("E selects nothing: the next key adds to the title instead of wiping it", async ({ page }) => {
  await open(page);
  await page.keyboard.press("e");
  await expect(titleField(page)).toBeFocused();
  await page.keyboard.type("!");
  await expect(titleField(page)).toHaveValue("Fix the sync loop!");
});

test("the empty rest of the title's line does not open the editor; the title's text does", async ({ page }) => {
  await open(page, 2);
  const text = await heading(page).evaluate((el) => {
    const range = document.createRange();
    range.selectNodeContents(el);
    const { right, top, height } = range.getBoundingClientRect();
    return { right, middle: top + height / 2 };
  });
  await page.mouse.click(text.right + 80, text.middle);
  await expect(form(page)).toHaveCount(0);
  await page.mouse.click(text.right - 20, text.middle);
  await expect(titleField(page)).toBeFocused();
});

test("Ctrl+Z brings back a wiped title, and Ctrl+Shift+Z and Ctrl+Y go forward again", async ({ page }) => {
  await open(page);
  await page.keyboard.press("e");
  await page.keyboard.press("Control+a");
  await page.keyboard.press("Backspace");
  await expect(titleField(page)).toHaveValue("");
  await page.keyboard.press("Control+z");
  await expect(titleField(page)).toHaveValue("Fix the sync loop");
  await page.keyboard.press("Control+Shift+z");
  await expect(titleField(page)).toHaveValue("");
  await page.keyboard.press("Control+z");
  await page.keyboard.press("Control+y");
  await expect(titleField(page)).toHaveValue("");
  await page.keyboard.press("Control+z");

  await page.keyboard.press("Control+a");
  await page.keyboard.type("x typed over it");
  for (let i = 0; i < 6; i++) await page.keyboard.press("Control+z");
  await expect(titleField(page)).toHaveValue("Fix the sync loop");
  await page.keyboard.press("Control+Enter");
  expect(await edits(page)).toEqual([]);
});

test("after a save, Ctrl+Z puts back the title and the description, once", async ({ page }) => {
  await open(page, 2);
  await page.keyboard.press("e");
  await page.keyboard.press("Control+a");
  await page.keyboard.type("Oops");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Control+End");
  await page.keyboard.type(" text");
  await page.keyboard.press("Control+Enter");
  await expect(heading(page)).toHaveText("Oops");
  await expect(page.getByText("undo edit")).toBeVisible();

  await page.keyboard.press("Control+z");
  await expect(heading(page)).toHaveText("Write the list docs");
  await expect(page.getByText("undo edit")).toHaveCount(0);
  await page.keyboard.press("Control+z");
  expect(await edits(page)).toEqual([
    { issueId: "I_2", title: "Oops", body: "Short text" },
    { issueId: "I_2", title: "Write the list docs", body: "Short" },
  ]);
});

test("an edit undone belongs to its issue: the next issue has nothing to undo", async ({ page }) => {
  await open(page, 1);
  await page.keyboard.press("e");
  await page.keyboard.type(" now");
  await page.keyboard.press("Control+Enter");
  await expect(heading(page)).toHaveText("Fix the sync loop now");
  await page.keyboard.press("j");
  await expect(heading(page)).toHaveText("Write the list docs");
  await page.keyboard.press("Control+z");
  expect((await edits(page)).length).toBe(1);
});

test("the bar is at the top and stays in sight, and turns into the question in the same place", async ({ page }) => {
  await open(page);
  await page.keyboard.press("e");
  const save = form(page).getByRole("button", { name: /^Save/ });
  await expect(form(page).getByRole("status")).toHaveText("Editing");
  const top = async (locator: ReturnType<Page["locator"]>) => (await locator.boundingBox())?.y ?? Number.NaN;
  expect(await top(save)).toBeLessThan(await top(titleField(page)));

  await page.keyboard.type("!");
  await expect(form(page).getByRole("status")).toHaveText("Unsaved changes");
  await main(page).evaluate((el) => el.scrollTo({ top: el.scrollHeight }));
  await expect(save).toBeInViewport({ ratio: 1 });
  await snap(page, "test-results/issue-edit-bar.png");

  await inbox(page).click();
  await expect(ask(page)).toBeInViewport({ ratio: 1 });
  const pane = await main(page).boundingBox();
  expect((await top(ask(page))) - (pane?.y ?? 0)).toBeLessThan(60);
  await snap(page, "test-results/issue-edit-leave.png");
});

test("the sidebar answers while a text is open: untouched it just goes", async ({ page }) => {
  await open(page);
  await page.keyboard.press("e");
  for (const button of await sidebar(page).getByRole("button").all()) await expect(button).toBeEnabled();
  await inbox(page).click();
  await expect(pageTitle(page)).toHaveText("Inbox");
  await expect(form(page)).toHaveCount(0);
  await expect(ask(page)).toHaveCount(0);
});

const WAYS_OUT: [string, (page: Page) => Promise<void>, string][] = [
  ["Inbox", (page) => inbox(page).click(), "Inbox"],
  ["a project", (page) => sidebar(page).getByRole("group", { name: "Core" }).getByRole("button", { name: "Issues" }).click(), "Core"],
  ["a pinned view", (page) => sidebar(page).getByRole("button", { name: "Urgent" }).click(), "Urgent"],
  ["All issues", (page) => sidebar(page).getByRole("button", { name: "All issues" }).click(), "All issues"],
  ["the crumb", (page) => detail(page).getByRole("navigation", { name: "Breadcrumbs" }).getByRole("button").first().click(), ""],
];
for (const [name, leave, lands] of WAYS_OUT) {
  test(`leaving through ${name} with changed text asks first, stays on Keep editing, and goes on Discard`, async ({ page }) => {
    await open(page);
    await page.keyboard.press("e");
    await page.keyboard.type(" for good");
    await leave(page);
    await expect(ask(page)).toBeVisible();
    await expect(titleField(page)).toHaveValue("Fix the sync loop for good");

    await ask(page).getByRole("button", { name: /^Keep editing/ }).click();
    await expect(ask(page)).toHaveCount(0);
    await expect(titleField(page)).toHaveValue("Fix the sync loop for good");

    await leave(page);
    await ask(page).getByRole("button", { name: /^Discard/ }).click();
    await expect(detail(page)).toHaveCount(0);
    if (lands !== "") await expect(pageTitle(page)).toHaveText(lands);
    expect(await edits(page)).toEqual([]);
  });
}

test("Save in the question saves and then goes where the person was going", async ({ page }) => {
  await open(page);
  await page.keyboard.press("e");
  await page.keyboard.type(" for good");
  await inbox(page).click();
  await ask(page).getByRole("button", { name: /^Save/ }).click();
  await expect(pageTitle(page)).toHaveText("Inbox");
  expect(await edits(page)).toEqual([{ issueId: "I_1", title: "Fix the sync loop for good", body: null }]);
});

test("Keep editing forgets where the person was going", async ({ page }) => {
  await open(page);
  await page.keyboard.press("e");
  await page.keyboard.type("!");
  await inbox(page).click();
  await ask(page).getByRole("button", { name: /^Keep editing/ }).click();
  await titleField(page).click();
  await page.keyboard.press("Escape");
  await ask(page).getByRole("button", { name: /^Discard/ }).click();
  await expect(heading(page)).toHaveText("Fix the sync loop");
  await expect(detail(page)).toBeVisible();
});

test("with the focus out of the fields the keys act on the issue, and never reach the title", async ({ page }) => {
  await open(page);
  await page.keyboard.press("e");
  await page.keyboard.type("!");
  await main(page).evaluate((el) => (el as HTMLElement).focus());
  await page.keyboard.press("p");
  await expect(page.locator(".field-menu")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(titleField(page)).toHaveValue("Fix the sync loop!");

  await main(page).evaluate((el) => (el as HTMLElement).focus());
  await page.keyboard.press("j");
  await expect(ask(page)).toBeVisible();
});

test("G then I asks too, and Ctrl+Z away from the fields still undoes the title", async ({ page }) => {
  await open(page);
  await page.keyboard.press("e");
  await page.keyboard.type("!");
  await main(page).evaluate((el) => (el as HTMLElement).focus());
  await page.keyboard.press("g");
  await page.keyboard.press("n");
  await expect(ask(page)).toBeVisible();
  await ask(page).getByRole("button", { name: /^Keep editing/ }).click();
  await main(page).evaluate((el) => (el as HTMLElement).focus());
  await page.keyboard.press("Control+z");
  await expect(titleField(page)).toHaveValue("Fix the sync loop");
});

test("an untouched text closes when the person clicks elsewhere; a changed one stays", async ({ page }) => {
  await open(page, 2);
  await page.keyboard.press("e");
  await detail(page).locator(".detail-side").getByText("Updated").click();
  await expect(form(page)).toHaveCount(0);

  await page.keyboard.press("e");
  await page.keyboard.type("!");
  await detail(page).locator(".detail-side").getByText("Updated").click();
  await expect(titleField(page)).toHaveValue("Write the list docs!");
});

test("the window losing the focus closes nothing", async ({ page }) => {
  await open(page);
  await page.keyboard.press("e");
  await page.evaluate(() => {
    window.dispatchEvent(new Event("blur"));
    // What the webview does: the field loses the focus, yet stays the document's active element.
    document.activeElement?.dispatchEvent(new FocusEvent("focusout", { bubbles: true, relatedTarget: null }));
  });
  await expect(titleField(page)).toBeVisible();
});

test("beside the list, opening another row asks before it drops the text", async ({ page }) => {
  // Wide enough for both panes.
  await page.setViewportSize({ width: 1500, height: 900 });
  await open(page);
  await page.keyboard.press("Escape");
  await chooseView(page, "Split");
  await expect(heading(page)).toHaveText("Fix the sync loop");
  await heading(page).click({ position: { x: 10, y: 8 } });
  await page.keyboard.type("!");
  // The first click on a row only points at it, and the text stays open; the next one opens it.
  const other = page.locator(".issue-row", { hasText: "Write the list docs" });
  await other.click();
  await expect(other).toHaveClass(/active/);
  await expect(titleField(page)).toHaveValue(/!/);
  await expect(ask(page)).toHaveCount(0);
  await other.click();
  await expect(ask(page)).toBeVisible();
  await expect(titleField(page)).toHaveValue(/!/);
  await ask(page).getByRole("button", { name: /^Discard/ }).click();
  await expect(heading(page)).toHaveText("Write the list docs");
});

test("body: the description keeps its own undo", async ({ page }) => {
  await open(page, 2);
  await page.keyboard.press("e");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Control+a");
  await page.keyboard.press("Backspace");
  await expect(body(page)).not.toContainText("Short");
  await page.keyboard.press("Control+z");
  await expect(body(page)).toContainText("Short");
  await expect(titleField(page)).toHaveValue("Write the list docs");
});

