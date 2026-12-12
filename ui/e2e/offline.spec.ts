import { expect, test } from "@playwright/test";
import { mockIpc } from "./tauri-mock.ts";

test("the IPC fixture blocks remote assets even if a test forgets its own routes", async ({ page }) => {
  // A sealed fallback keeps the test itself offline even when the guard is broken.
  const asset = "https://assets.invalid/avatar.png";
  let escaped = false;
  await page.context().route(asset, (route) => {
    escaped = true;
    return route.fulfill({ status: 404 });
  });
  await mockIpc(page, {});
  await page.setContent(`<img alt="Avatar" src="${asset}">`);
  expect(escaped).toBe(false);
});
