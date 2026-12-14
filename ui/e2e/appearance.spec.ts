import { expect, test, type Page } from "@playwright/test";
import { calls, EMPTY_SNAPSHOT, failure, issueView, mockIpc } from "./tauri-mock.ts";
import { pickOption } from "./select.ts";
import dark from "../src/themes/pard-dark.json" with { type: "json" };
import light from "../src/themes/gruvbox-light.json" with { type: "json" };

const initial = { theme: dark.name, ui_font: null, mono_font: null, themes: [] };

async function start(page: Page, answers: Record<string, unknown> = {}) {
  await mockIpc(page, {
    app_info: { name: "pard", header: "less noise. more progress.", version: "0.1.0" },
    auth_state: true,
    sources: { repos: ["kuxyy/pard"], projects: [] },
    snapshot: { ...EMPTY_SNAPSHOT, issues: [issueView(1)] },
    system_fonts: ["Consolas", "Verdana"],
    ...answers,
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
}

async function token(page: Page, name: string) {
  return page.evaluate((key) => document.documentElement.style.getPropertyValue(key), name);
}

test("preview changes the entire window, Escape reverts, and Save persists both fonts", async ({ page }) => {
  await start(page);
  const trigger = page.getByRole("button", { name: "Appearance", exact: true });
  await trigger.click();
  const modal = page.getByRole("dialog", { name: "Appearance", exact: true });
  const theme = modal.locator(".appearance-theme-select").filter({ hasText: light.name });
  await theme.click();
  await expect.poll(() => token(page, "--bg-app")).toBe(light.colors["bg/app"]);
  await page.keyboard.press("Escape");
  await expect.poll(() => token(page, "--bg-app")).toBe(dark.colors["bg/app"]);
  expect(await calls(page, "set_appearance")).toHaveLength(0);
  await page.keyboard.press("Control+k");
  await page.getByRole("combobox", { name: "Search commands" }).fill("change theme");
  await page.keyboard.press("Enter");
  await theme.click();
  await pickOption(modal.getByLabel("UI font", { exact: true }), "Verdana");
  await pickOption(modal.getByLabel("Mono font", { exact: true }), "Consolas");
  await modal.getByRole("button", { name: "Save", exact: true }).click();
  await expect(modal).toHaveCount(0);
  expect(await token(page, "--font-ui")).toContain("Verdana");
  expect(await token(page, "--font-mono")).toContain("Consolas");
  expect((await calls(page, "set_appearance"))[0]?.args).toEqual({
    appearance: { ...initial, theme: light.name, ui_font: "Verdana", mono_font: "Consolas" },
  });
  expect(await calls(page, "snapshot")).toHaveLength(1);
});

test("an imported theme with unreadable text cannot be saved", async ({ page }) => {
  await start(page);
  await page.getByRole("button", { name: "Appearance" }).click();
  await page.getByRole("button", { name: "Import JSON" }).click();
  const theme = { ...dark, name: "Unreadable", colors: { ...dark.colors, "text/primary": dark.colors["bg/app"] } };
  await page.locator('input[type="file"]').setInputFiles({
    name: "bad.json", mimeType: "application/json", buffer: Buffer.from(JSON.stringify(theme)),
  });
  await expect(page.getByRole("dialog")).toContainText("text/primary");
  await expect(page.getByRole("button", { name: "Import theme", exact: true })).toBeDisabled();
  expect(await calls(page, "set_appearance")).toHaveLength(0);
});

test("a persisted theme is restored on startup and a failed save keeps the draft", async ({ page }) => {
  await start(page, { appearance: { ...initial, theme: light.name }, set_appearance: failure("Storage full") });
  await expect.poll(() => token(page, "--bg-app")).toBe(light.colors["bg/app"]);
  await page.getByRole("button", { name: "Appearance" }).click();
  await page.getByRole("button", { name: "Duplicate Pard Dark" }).click();
  await page.getByLabel("accent hex value", { exact: true }).fill("#6B57D6");
  await page.getByRole("button", { name: "Apply theme" }).click();
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("dialog")).toContainText(/could not save|storage full/i);
  await page.keyboard.press("Escape");
  await expect.poll(() => token(page, "--bg-app")).toBe(light.colors["bg/app"]);
});

test("imported colors and a renamed copy survive a round trip through the preference command", async ({ page }) => {
  await start(page);
  await page.getByRole("button", { name: "Appearance" }).click();
  await page.getByRole("button", { name: "Import JSON" }).click();
  const theme = { ...dark, name: "Night Shift", colors: { ...dark.colors, accent: "#6B57D6" } };
  await page.locator('input[type="file"]').setInputFiles({
    name: "night.json", mimeType: "application/json", buffer: Buffer.from(JSON.stringify(theme)),
  });
  await page.getByRole("button", { name: "Import theme", exact: true }).click();
  await page.getByRole("button", { name: "Duplicate Night Shift" }).click();
  await page.getByLabel("Theme name", { exact: true }).fill("Moonrise");
  await page.getByLabel("accent hex value", { exact: true }).fill("#4E64CE");
  await page.getByRole("button", { name: "Apply theme" }).click();
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  const copy = { ...theme, name: "Moonrise", colors: { ...theme.colors, accent: "#4E64CE" } };
  expect((await calls(page, "set_appearance"))[0]?.args).toEqual({
    appearance: { ...initial, theme: copy.name, themes: [theme, copy] },
  });
  expect(await token(page, "--accent")).toBe(copy.colors.accent);
  await page.getByRole("button", { name: "Appearance" }).click();
  await expect(page.getByRole("button", { name: "Edit Moonrise" })).toBeVisible();
});

test("the editor keeps the overlay's alpha when its color changes", async ({ page }) => {
  await start(page);
  await page.getByRole("button", { name: "Appearance" }).click();
  await page.getByRole("button", { name: `Duplicate ${dark.name}` }).click();
  const hex = page.getByLabel("overlay hex value", { exact: true });
  await hex.fill("#11223344");
  await expect(hex).toHaveValue("#11223344");
  await page.getByLabel("overlay color picker", { exact: true }).fill("#aabbcc");
  await expect(hex).toHaveValue("#AABBCC44");
  await expect.poll(() => token(page, "--overlay")).toBe("#AABBCC44");
});
