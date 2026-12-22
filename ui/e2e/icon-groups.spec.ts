import { expect, test, type Page } from "@playwright/test";
import { EMPTY_SNAPSHOT, mockIpc, PARD_PLANNING, pardProjectView, plannedView, snap } from "./tauri-mock.ts";
import { FEATURED_ICONS, iconLabel } from "../src/icons/catalogue.ts";
import { ICON_GROUPS } from "../src/icons/icon-groups.ts";

// The curated icon picker (issue #57): suggested icons first, then groups with a heading, and one
// flat grid by relevance while a search is typed.

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

async function openPicker(page: Page, icon = "box") {
  const projects = [pardProjectView("pp_1", "Core", ["kuxyy/pard"], icon)];
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    available_sources: { repos: [] },
    snapshot: { ...EMPTY_SNAPSHOT, issues: [plannedView(1, "One", { status: ["Todo", "Planned"] })], planning: [PARD_PLANNING], pard_projects: projects },
    fetch: { ...EMPTY_SNAPSHOT, pard_projects: projects },
  });
  await page.goto("/");
  await page.locator(".sidebar [data-project]").filter({ hasText: "Core" }).first().click({ button: "right" });
  await page.getByRole("menuitem", { name: /^Edit/ }).click();
  await page.getByRole("button", { name: /^Project icon: / }).click();
  await expect(find(page)).toBeFocused();
}

const find = (page: Page) => page.getByRole("combobox", { name: "Find an icon" });
const grid = (page: Page) => page.getByRole("listbox", { name: "Icons" });
const active = async (page: Page) => {
  const id = await find(page).getAttribute("aria-activedescendant");
  return page.locator(`[id="${id}"]`);
};

test("it opens on Suggested, with the next group under its own heading", async ({ page }) => {
  await openPicker(page, FEATURED_ICONS[0]);
  const suggested = grid(page).getByRole("group", { name: "Suggested" });
  await expect(suggested).toBeVisible();
  const names = await suggested.getByRole("option").evaluateAll((all) => all.map((el) => el.getAttribute("aria-label")));
  expect(names.length).toBeGreaterThan(8);
  expect(names).toEqual(FEATURED_ICONS.slice(0, names.length).map(iconLabel));
  await grid(page).evaluate((el) => {
    let at: Element | null = el;
    while (at && at.scrollHeight <= at.clientHeight + 1) at = at.parentElement ?? null;
    (at ?? el.querySelector("*"))?.scrollTo({ top: 160 });
  });
  await expect(grid(page).getByRole("group", { name: ICON_GROUPS[0]?.label ?? "" })).toBeVisible();
  await snap(page, "test-results/icon-groups.png");
  expect(await grid(page).getByRole("option").count(), "only the rows in sight are drawn").toBeLessThan(200);
});

test("the arrows cross from one group into the next, and Enter picks", async ({ page }) => {
  await openPicker(page, FEATURED_ICONS[32]);
  await page.keyboard.press("ArrowDown");
  await expect(await active(page)).toHaveAccessibleName(iconLabel(ICON_GROUPS[0]?.icons[0] ?? ""));
  await expect(await active(page)).toBeInViewport();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: `Project icon: ${iconLabel(ICON_GROUPS[0]?.icons[0] ?? "")}` })).toBeVisible();
});

test("an icon from deep in a group is in sight and chosen when the picker opens", async ({ page }) => {
  const deep = ICON_GROUPS[3]?.icons.filter((name) => !(FEATURED_ICONS as readonly string[]).includes(name)).at(-1) ?? "";
  await openPicker(page, deep);
  const option = grid(page).getByRole("option", { name: iconLabel(deep), exact: true });
  await expect(option).toHaveAttribute("aria-selected", "true");
  await expect(option).toBeInViewport();
});

test("a search is one flat grid, best match first; clearing it brings the groups back", async ({ page }) => {
  await openPicker(page);
  await page.keyboard.type("rocket");
  await expect(grid(page).getByRole("option").first()).toHaveAccessibleName("Rocket");
  await expect(grid(page).getByRole("group")).toHaveCount(0);
  await find(page).fill("");
  await expect(grid(page).getByRole("group", { name: "Suggested" })).toBeVisible();
});
