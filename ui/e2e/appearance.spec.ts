import { expect, test, type Page } from "@playwright/test";
import { calls, EMPTY_SNAPSHOT, failure, issueView, mockIpc, snap, tokenRgb } from "./tauri-mock.ts";
import { settled } from "./motion.ts";
import { installFonts } from "./installed-fonts.ts";
import { pickOption } from "./select.ts";
import dark from "../src/themes/pard-dark.json" with { type: "json" };
import light from "../src/themes/gruvbox-light.json" with { type: "json" };
import { generateTheme } from "../src/themes/generate.ts";

const initial = { theme: dark.name, ui_font: null, mono_font: null, themes: [] };

async function start(page: Page, answers: Record<string, unknown> = {}) {
  // The test machine has neither: Appearance only saves a font that paints (see the test below).
  await installFonts(page, { Verdana: "ui", Consolas: "mono" });
  await mockIpc(page, {
    app_info: { name: "pard", header: "less noise. more progress.", version: "0.1.0" },
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    snapshot: { ...EMPTY_SNAPSHOT, issues: [issueView(1)] },
    system_fonts: ["Consolas", "Verdana"],
    ...answers,
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
}

/** A preset opens in the generator: the color by color editor is behind Advanced. */
async function advanced(page: Page) {
  await page.getByRole("button", { name: "Advanced", exact: true }).click();
}

const slider = (page: Page) => page.getByRole("slider", { name: /Contrast/ });
const hexField = (page: Page, label: string) => page.getByLabel(`${label} hex value`, { exact: true });

async function token(page: Page, name: string) {
  return page.evaluate((key) => document.documentElement.style.getPropertyValue(key), name);
}

test("a font that does not paint here is said so, and Save waits until it is gone", async ({ page }) => {
  await start(page, { system_fonts: ["Consolas", "Verdana", "Nowhere Sans"] });
  await page.getByRole("button", { name: "Appearance", exact: true }).click();
  const modal = page.getByRole("dialog", { name: "Appearance", exact: true });
  const save = modal.getByRole("button", { name: "Save", exact: true });
  await pickOption(modal.getByLabel("UI font", { exact: true }), "Nowhere Sans");
  await expect(modal.getByRole("alert")).toHaveText(/Nowhere Sans does not paint in this window/);
  await expect(save).toBeDisabled();
  await pickOption(modal.getByLabel("UI font", { exact: true }), "Verdana");
  await expect(modal.getByRole("alert")).toHaveCount(0);
  await expect(save).toBeEnabled();
  await pickOption(modal.getByLabel("UI font", { exact: true }), "Nowhere Sans");
  await modal.getByRole("button", { name: "Reset to Inter" }).click();
  await expect(save).toBeEnabled();
  expect(await calls(page, "set_appearance")).toHaveLength(0);
});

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
  await advanced(page);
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
  await advanced(page);
  const hex = page.getByLabel("overlay hex value", { exact: true });
  await hex.fill("#11223344");
  await expect(hex).toHaveValue("#11223344");
  await page.getByLabel("overlay color picker", { exact: true }).fill("#aabbcc");
  await expect(hex).toHaveValue("#AABBCC44");
  await expect.poll(() => token(page, "--overlay")).toBe("#AABBCC44");
});

test("a theme made with the generator previews live, is saved with its inputs and reopens with them", async ({
  page,
  context,
}) => {
  await start(page);
  await page.getByRole("button", { name: "Appearance" }).click();
  await page.getByRole("button", { name: "New theme", exact: true }).click();
  await page.getByLabel("Theme name", { exact: true }).fill("Harbor");
  await hexField(page, "Base color").fill("#101820");
  await hexField(page, "Accent color").fill("#3366FF");
  await slider(page).fill("70");
  const made = generateTheme({ name: "Harbor", kind: "dark", base: "#101820", accent: "#3366FF", contrast: 70 });
  await expect.poll(() => token(page, "--accent")).toBe(made.colors.accent);
  expect(await token(page, "--bg-app")).toBe(made.colors["bg/app"]);
  // Advanced is closed: none of its fields takes the focus.
  await expect(page.getByLabel("accent hex value", { exact: true })).not.toBeVisible();
  await settled(page.getByRole("dialog"));
  await snap(page, test.info().outputPath("appearance-generator.png"));

  await page.getByRole("button", { name: "Apply theme" }).click();
  await settled(page.getByRole("dialog"));
  await snap(page, test.info().outputPath("appearance-themes.png"));
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  const stored = {
    name: "Harbor",
    kind: "dark",
    colors: made.colors,
    generator: { base: "#101820", accent: "#3366FF", contrast: 70 },
  };
  const [save] = await calls(page, "set_appearance");
  expect(save?.args).toEqual({ appearance: { ...initial, theme: "Harbor", themes: [stored] } });

  // The app as it starts the next time, with what was saved.
  const next = await context.newPage();
  await start(next, { appearance: (save?.args as { appearance: unknown }).appearance });
  await next.getByRole("button", { name: "Appearance" }).click();
  await next.getByRole("button", { name: "Edit Harbor" }).click();
  await expect(hexField(next, "Base color")).toHaveValue("#101820");
  await expect(hexField(next, "Accent color")).toHaveValue("#3366FF");
  await expect(slider(next)).toHaveValue("70");
  expect(await token(next, "--accent")).toBe(made.colors.accent);
});

test("a color edited by hand detaches the theme from the generator and its inputs are not saved", async ({ page }) => {
  await start(page);
  await page.getByRole("button", { name: "Appearance" }).click();
  await page.getByRole("button", { name: `Duplicate ${dark.name}` }).click();
  // The preset's own inputs.
  await expect(slider(page)).toHaveValue("27");
  await advanced(page);
  await page.getByLabel("accent hex value", { exact: true }).fill("#6B57D6");
  await expect(page.getByRole("status").filter({ hasText: "detached from the generator" })).toBeVisible();
  await expect(slider(page)).toBeDisabled();
  await expect(hexField(page, "Base color")).toBeDisabled();
  await settled(page.locator(".appearance-dialog .collapse"));
  await snap(page, test.info().outputPath("appearance-detached.png"));

  await page.getByRole("button", { name: "Use the generator again" }).click();
  await expect(slider(page)).toBeEnabled();
  await expect(page.getByLabel("accent hex value", { exact: true })).toHaveValue(dark.colors.accent);

  await page.getByLabel("accent hex value", { exact: true }).fill("#6B57D6");
  await page.getByRole("button", { name: "Apply theme" }).click();
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  const copy = { name: `${dark.name} Copy`, kind: "dark", colors: { ...dark.colors, accent: "#6B57D6" } };
  expect((await calls(page, "set_appearance"))[0]?.args).toEqual({
    appearance: { ...initial, theme: copy.name, themes: [copy] },
  });
});

test("durations stay in the UI font and the success sentence in the text color", async ({ page }) => {
  await start(page);
  await page.getByRole("button", { name: "Appearance", exact: true }).click();
  const specimen = page.locator(".appearance-specimen-meta");
  await expect(specimen).toHaveText("14ms · a8f3c1e");
  await expect(specimen).not.toHaveCSS("font-family", /Mono/);
  await expect(specimen.locator(".sha")).toHaveCSS("font-family", /Mono/);

  await page.getByRole("button", { name: "New theme" }).click();
  const banner = page.locator(".appearance-banner.ok .appearance-banner-title");
  await expect(banner).toContainText("WCAG AA contrast checks pass");
  expect(await banner.evaluate((el) => getComputedStyle(el).color)).toBe(await tokenRgb(page, "--text-primary"));
  const icon = banner.locator("svg");
  expect(await icon.evaluate((el) => getComputedStyle(el).color)).toBe(await tokenRgb(page, "--check-success"));
});
