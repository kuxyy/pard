import { expect, test, type Page } from "@playwright/test";
import { calls, EMPTY_SNAPSHOT, mockIpc, pardProjectView, snap, tokenRgb } from "./tauri-mock.ts";

// How Sources is laid out (docs/design.md › Sources, ADR-0013): repositories only, grouped by
// owner with the viewer's own first, and a note on each repository a pard project holds.
// What the choices do is in screens.spec.ts.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

const REPOS = [
  { full_name: "acme/api", private: false, archived: false },
  { full_name: "acme/web", private: true, archived: false },
  { full_name: "kuxyy/pard", private: false, archived: false },
  { full_name: "kuxyy/notes", private: false, archived: false },
  { full_name: "beta/site", private: false, archived: false },
];

async function open(page: Page, chosen: string[], projects: ReturnType<typeof pardProjectView>[] = []) {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: chosen, projects: [{ id: "PVT_kept", title: "Kept" }] },
    available_sources: { repos: REPOS, projects: [] },
    set_sources: null,
    snapshot: { ...EMPTY_SNAPSHOT, pard_projects: projects },
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  // With nothing chosen the app opens on Sources itself.
  if (chosen.length > 0) await page.getByRole("button", { name: "Sources", exact: true }).click();
  await expect(page.getByRole("listbox", { name: "Sources" })).toBeFocused();
}

test("the page asks only for repositories, grouped by owner with the viewer's own first", async ({ page }) => {
  await open(page, ["kuxyy/pard"]);
  await expect(page.getByText("Choose the repositories pard syncs.")).toBeVisible();
  // The list offers no GitHub Project; the one link to copy from one is in the footer.
  await expect(page.getByRole("listbox", { name: "Sources" }).getByText(/Project/)).toHaveCount(0);
  const owners = await page.locator(".source-heading").allTextContents();
  // The mock's viewer is kuxyy; the others follow by name.
  expect(owners).toEqual(["kuxyy", "acme", "beta"]);
  await snap(page, "test-results/sources-grouped.png");
});

test("a repository held by pard projects says which", async ({ page }) => {
  await open(page, ["acme/api", "acme/web"], [
    pardProjectView("pp_1", "Backend", ["acme/api"]),
    pardProjectView("pp_2", "Web", [["acme/api", "ui"], "acme/web"]),
  ]);
  await expect(page.getByRole("option", { name: /acme\/api/ })).toContainText("In Backend, Web");
  await expect(page.getByRole("option", { name: /acme\/web/ })).toContainText("In Web");
  await expect(page.getByRole("option", { name: /kuxyy\/pard/ })).not.toContainText("In ");
});

test("the focused list marks its current row and draws no ring around the whole page", async ({ page }) => {
  await open(page, ["kuxyy/notes"]);
  const list = page.getByRole("listbox", { name: "Sources" });
  await page.keyboard.press("ArrowDown");
  await expect(list).toHaveCSS("outline-style", "none");
  await expect(page.locator(".source-row.active")).toHaveCount(1);
  await page.mouse.move(0, 0);
  await expect(page.locator(".source-row.active")).toHaveCSS("background-color", await tokenRgb(page, "--bg-selected-rest"));
  await page.locator(".source-row.active").hover();
  await expect(page.locator(".source-row.active")).toHaveCSS("background-color", await tokenRgb(page, "--bg-selected"));
});

test("saving sends the repositories and keeps the GitHub Projects it never shows", async ({ page }) => {
  await open(page, []);
  await page.keyboard.press("Space");
  await page.keyboard.press("Enter");
  const [call] = await calls(page, "set_sources");
  expect(call?.args).toEqual({ sources: { repos: ["kuxyy/pard"], projects: [{ id: "PVT_kept", title: "Kept" }] } });
});

test("an account with nothing to offer is not told its search failed", async ({ page }) => {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: [], projects: [] },
    available_sources: { repos: [], projects: [] },
    snapshot: EMPTY_SNAPSHOT,
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await expect(page.getByText("No repositories to show.")).toBeVisible();
  await page.getByRole("searchbox", { name: "Search sources" }).fill("pard");
  await expect(page.getByText("No repository matches.")).toBeVisible();
});

for (const width of [1200, 800]) {
  test(`at ${width} px nothing is cut off sideways`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await open(page, ["acme/api"], [pardProjectView("pp_1", "A project with a rather long name indeed", ["acme/api"])]);
    const list = page.getByRole("listbox", { name: "Sources" });
    expect(await list.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
    await snap(page, `test-results/sources-${width}.png`);
  });
}
