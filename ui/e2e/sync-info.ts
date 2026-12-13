import { expect, type Page } from "@playwright/test";

/**
 * Checks a line of the sidebar's sync info: hovers the `i`, reads its popover, and moves the
 * pointer away again. The keyboard focus stays where it was.
 */
export async function expectSyncInfo(page: Page, line: string): Promise<void> {
  await page.mouse.move(600, 2);
  await page.getByRole("button", { name: "Sync status" }).hover();
  await expect(page.getByRole("tooltip")).toContainText(line);
  await page.mouse.move(600, 2);
  await expect(page.getByRole("tooltip")).toHaveCount(0);
}
