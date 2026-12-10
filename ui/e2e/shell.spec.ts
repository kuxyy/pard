import { expect, test } from "@playwright/test";
import { mockIpc } from "./tauri-mock.ts";
import ayuDark from "../src/themes/ayu-dark.json" with { type: "json" };

/** `#10141C` as the browser reports a computed color: `rgb(16, 20, 28)`. */
function computed(hex: string): string {
  const n = Number.parseInt(hex.slice(1), 16);
  return `rgb(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255})`;
}

test.beforeEach(async ({ page }) => {
  await mockIpc(page, {
    app_info: { name: "pard", header: "less noise. more progress.", version: "0.1.0" },
    auth_state: false,
  });
});

test("the first screen shows the name and the header from the engine", async ({ page }) => {
  await page.goto("/");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("pard");
  await expect(page.getByText("less noise. more progress.")).toBeVisible();
  await page.screenshot({ path: "test-results/shell.png" });
});

test("the shell starts in Ayu Dark with Geist", async ({ page }) => {
  await page.goto("/");
  await expect(page.getByText("less noise. more progress.")).toBeVisible();
  const body = page.locator("body");
  await expect(body).toHaveCSS("background-color", computed(ayuDark.colors["bg/app"]));
  await expect(body).toHaveCSS("color", computed(ayuDark.colors["text/primary"]));
  await expect(page.getByText("less noise. more progress.")).toHaveCSS(
    "color",
    computed(ayuDark.colors["text/secondary"]),
  );
  // document.fonts.check() answers true for a family that was never registered, so look for
  // the bundled faces themselves and require that they loaded.
  const loaded = await page.evaluate(async () => {
    await document.fonts.ready;
    const families = [...document.fonts].filter((f) => f.status === "loaded").map((f) => f.family);
    return [...new Set(families.map((f) => f.replaceAll('"', "")))].sort();
  });
  expect(loaded).toEqual(["Geist Mono Variable", "Geist Variable"]);
});
