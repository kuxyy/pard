import { expect, test } from "@playwright/test";
import { deferred, mockIpc, settle } from "./tauri-mock.ts";
import pardDark from "../src/themes/pard-dark.json" with { type: "json" };
import tauri from "../../src-tauri/tauri.conf.json" with { type: "json" };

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

test("the shell starts in Pard Dark with Inter and the header from the engine", async ({ page }) => {
  expect(tauri.app.windows[0]?.backgroundColor).toBe(pardDark.colors["bg/app"]);
  await page.goto("/");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("pard");
  await expect(page.getByText("less noise. more progress.")).toBeVisible();
  const body = page.locator("body");
  await expect(body).toHaveCSS("background-color", computed(pardDark.colors["bg/app"]));
  await expect(body).toHaveCSS("color", computed(pardDark.colors["text/primary"]));
  await expect(page.getByText("less noise. more progress.")).toHaveCSS(
    "color",
    computed(pardDark.colors["text/secondary"]),
  );
  // document.fonts.check() answers true for a family that was never registered, so look for
  // the bundled faces themselves and require that they loaded.
  const loaded = await page.evaluate(async () => {
    // Nothing on this screen is code, so the mono face is asked for by name: an unbundled one
    // would not load.
    await document.fonts.load('13px "Geist Mono Variable"');
    await document.fonts.ready;
    const families = [...document.fonts].filter((f) => f.status === "loaded").map((f) => f.family);
    return [...new Set(families.map((f) => f.replaceAll('"', "")))].sort();
  });
  expect(loaded).toEqual(["Geist Mono Variable", "Inter Variable"]);
  // The root text is the `ui` type style of src/themes/scale.css.
  await expect(body).toHaveCSS("font-size", "13px");
  await expect(body).toHaveCSS("line-height", "16px");
  await expect(body).toHaveCSS("font-weight", "450");
});

test("sign-in keeps light text on the night scene without changing the saved light theme", async ({ page }) => {
  await mockIpc(page, {
    app_info: { name: "pard", header: "less noise. more progress.", version: "0.1.0" },
    auth_state: false,
    appearance: { theme: "Pard Light", ui_font: null, mono_font: null, themes: [] },
  });
  await page.goto("/");
  await expect(page.locator("html")).toHaveCSS("color-scheme", "light");
  await expect(page.getByRole("heading", { name: "pard" })).toHaveCSS("color", computed(pardDark.colors["text/primary"]));
});

test("the starting screen uses EmptyState while auth_state is pending", async ({ page }) => {
  await mockIpc(page, {
    app_info: { name: "pard", header: "less noise. more progress.", version: "0.1.0" },
    auth_state: deferred("auth_state"),
  });
  await page.goto("/");
  const busy = page.locator("main.screen[aria-busy='true']");
  await expect(busy).toBeVisible();
  await expect(busy.locator(".empty-state")).toBeVisible();
  await expect(busy.getByRole("heading", { level: 2, name: "Starting pard" })).toBeVisible();

  await settle(page, "auth_state", false);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("pard");
});
