import { expect, type Locator, type Page } from "@playwright/test";

/** Hovers `target` and expects its tooltip to read `text` (label, then keys). */
export async function expectHint(page: Page, target: Locator, text: string | RegExp) {
  await page.mouse.move(0, 0);
  await target.hover();
  await expect(page.getByRole("tooltip")).toHaveText(text);
  await page.mouse.move(0, 0);
  await expect(page.getByRole("tooltip")).toHaveCount(0);
}
