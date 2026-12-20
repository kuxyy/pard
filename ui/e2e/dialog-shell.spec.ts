import { expect, test, type Page } from "@playwright/test";
import { EMPTY_SNAPSHOT, issueView, mockIpc, pardProjectView, todoView, PARD_PLANNING } from "./tauri-mock.ts";
import { openSelect } from "./select.ts";

// What every dialog shares through DialogShell, tried on the ones the other specs leave out:
// the focus goes back to what had it, Tab stays inside, and Esc leaves.

const REPO = "kuxyy/pard";
const BACKEND = pardProjectView("pp_1", "Backend", [REPO], "Rocket");

async function start(page: Page) {
  await mockIpc(page, {
    app_info: { name: "pard", header: "less noise. more progress.", version: "0.1.0" },
    auth_state: true,
    viewer: "kuxyy",
    sources: { repos: [REPO] },
    available_sources: { repos: [{ full_name: REPO, private: true, archived: false }] },
    snapshot: {
      ...EMPTY_SNAPSHOT,
      issues: [todoView(1, "First issue"), issueView(2, "Second issue")],
      planning: [PARD_PLANNING],
      pard_projects: [BACKEND],
    },
    fetch: EMPTY_SNAPSHOT,
    repo_issue_options: [],
    delete_pard_project: null,
  });
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeFocused();
}

test("the project editor gives the focus back to the button that opened it", async ({ page }) => {
  await start(page);
  const opener = page.getByRole("button", { name: "New project" }).first();
  await opener.click();
  const editor = page.getByRole("dialog", { name: /project$/ });
  await expect(editor.getByRole("textbox", { name: "Name" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(editor).toHaveCount(0);
  await expect(opener).toBeFocused();
});

test("Tab stays inside the question before a delete, in both directions", async ({ page }) => {
  await start(page);
  await page.locator('.sidebar [data-project]').filter({ hasText: "Backend" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Delete" }).click();
  const ask = page.getByRole("alertdialog", { name: "Delete Backend?" });
  const cancel = ask.getByRole("button", { name: "Cancel" });
  const remove = ask.getByRole("button", { name: "Delete" });
  await expect(cancel).toBeFocused();
  await page.keyboard.press("Shift+Tab");
  await expect(remove).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(cancel).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(ask).toHaveCount(0);
});

test("Tab stays inside the new issue, and Esc leaves it with the focus back on the list", async ({ page }) => {
  await start(page);
  await page.keyboard.press("c");
  const form = page.getByRole("dialog", { name: "New issue" });
  await expect(form).toBeVisible();
  const repo = form.getByRole("combobox", { name: "Repository" });
  await repo.focus();
  await page.keyboard.press("Shift+Tab");
  await expect(form.getByRole("button", { name: /Create issue/ })).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(repo).toBeFocused();
  // Nothing was typed: Esc, said where the editor listens, leaves at once.
  await form.getByRole("textbox", { name: "Title" }).focus();
  await page.keyboard.press("Escape");
  await expect(form).toHaveCount(0);
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeFocused();
});

test("when what had the focus is gone, the sync dialog sends it to the sync button", async ({ page }) => {
  await start(page);
  await page.getByRole("button", { name: "Sync projects" }).click();
  const dialog = page.getByRole("dialog", { name: /Projects on every computer/ });
  await expect(dialog).toBeVisible();
  // The opener leaves while the dialog is open; a button of the same kind stands in its place.
  await page.evaluate(() => {
    const button = document.querySelector("[data-sync-button]");
    const stand = button?.cloneNode(true);
    if (stand instanceof HTMLButtonElement) stand.disabled = false;
    if (stand !== undefined) button?.replaceWith(stand);
  });
  await dialog.getByRole("button").first().focus();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(page.locator("[data-sync-button]")).toBeFocused();
});

test("Esc closes an open icon grid first and the editor only the next time", async ({ page }) => {
  await start(page);
  await page.getByRole("button", { name: "New project" }).first().click();
  const editor = page.getByRole("dialog", { name: /project$/ });
  await editor.getByRole("button", { name: /^Project icon:/ }).click();
  const grid = editor.getByRole("combobox", { name: "Find an icon" });
  await expect(grid).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(grid).toHaveCount(0);
  await expect(editor).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(editor).toHaveCount(0);
});

test("Esc closes an open select of the sync dialog first and the dialog only the next time", async ({ page }) => {
  await start(page);
  await page.getByRole("button", { name: "Sync projects" }).click();
  const dialog = page.getByRole("dialog", { name: /Projects on every computer/ });
  await dialog.getByRole("radio", { name: "Use one of mine" }).check();
  const list = await openSelect(dialog.getByRole("combobox", { name: "Private repository" }));
  await page.keyboard.press("Escape");
  await expect(list).toHaveCount(0);
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
});
