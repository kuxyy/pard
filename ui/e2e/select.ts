import { expect, type Locator, type Page } from "@playwright/test";
import { settled } from "./motion.ts";

// Driving a <Select> (src/screens/Select.tsx): Playwright's `selectOption` only knows the native one.
// The chosen value is the trigger's `data-value` and its text the chosen label.

/** Opens the list and returns it, once its enter motion ended (base.css › Surfaces and motion). */
export async function openSelect(trigger: Locator): Promise<Locator> {
  await trigger.click();
  await expect(trigger).toHaveAttribute("aria-expanded", "true");
  const list = trigger.page().locator(`[id="${await trigger.getAttribute("aria-controls")}"]`);
  await settled(list);
  return list;
}

/** Picks the option that reads exactly `label`. */
export async function pickOption(trigger: Locator, label: string) {
  const list = await openSelect(trigger);
  await list.getByRole("option", { name: label, exact: true }).click();
  await expect(list).toHaveCount(0);
}

/** The list reads exactly these options, in order; it is closed again afterwards. */
export async function expectOptions(trigger: Locator, labels: string[]) {
  const list = await openSelect(trigger);
  await expect(list.getByRole("option")).toHaveText(labels);
  await trigger.press("Escape");
  await expect(list).toHaveCount(0);
}

/**
 * One of the issue list's filters ("Filter by label"): they sit in the filter menu, which this
 * opens when it is closed.
 */
export async function issueFilter(page: Page, name: string): Promise<Locator> {
  const button = page.locator(".filter-pop-button");
  if ((await button.getAttribute("aria-expanded")) !== "true") await button.click();
  const select = page.getByRole("group", { name: "Filters" }).getByRole("combobox", { name });
  await expect(select).toBeVisible();
  return select;
}

/** The button of the issue list's view menu; its name is the view on screen ("View: Board"). */
export const viewButton = (page: Page) => page.locator(".view-menu-button");

/** Picks a view (List, Board, Timeline, Split) from the issue list's view menu. */
export async function chooseView(page: Page, name: string) {
  await viewButton(page).click();
  await page.getByRole("menu", { name: "View" }).getByRole("menuitemradio", { name, exact: true }).click();
  await expect(viewButton(page)).toHaveAccessibleName(`View: ${name}`);
}
