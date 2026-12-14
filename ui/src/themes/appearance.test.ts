import { test } from "node:test";
import assert from "node:assert/strict";

import { BUILT_IN_THEMES, COLOR_TOKENS, DEFAULT_FONTS, DEFAULT_THEME, cssVar, type ThemeFile } from "./tokens.ts";
import {
  DEFAULT_APPEARANCE,
  TOKEN_GROUPS,
  applyAppearance,
  applyLiveThemePreview,
  duplicateTheme,
  formatFontStack,
  normalizeSystemFonts,
  parseThemeJson,
  resolveAppearance,
  themeToCssVars,
  type AppearanceView,
  type StyleTarget,
} from "./appearance.ts";

function fakeRoot(): { root: StyleTarget; vars: Map<string, string> } {
  const vars = new Map<string, string>();
  const root: StyleTarget = {
    style: {
      colorScheme: "",
      setProperty(name: string, value: string) {
        vars.set(name, value);
      },
    },
  };
  return { root, vars };
}

test("TOKEN_GROUPS covers all 29 COLOR_TOKENS exactly once", () => {
  const listed = TOKEN_GROUPS.flatMap((g) => g.tokens.map((t) => t.token));
  assert.equal(listed.length, COLOR_TOKENS.length);
  assert.deepEqual([...listed].sort(), [...COLOR_TOKENS].sort());
});

test("DEFAULT_APPEARANCE matches the IPC defaults", () => {
  assert.deepEqual(DEFAULT_APPEARANCE, {
    theme: "Ayu Dark",
    ui_font: null,
    mono_font: null,
    themes: [],
  });
});

test("applyAppearance sets all 29 color tokens, independent fonts and colorScheme", () => {
  const { root, vars } = fakeRoot();
  const gruvboxLight = BUILT_IN_THEMES.find((t) => t.name === "Gruvbox Light") as ThemeFile;
  const resolved = applyAppearance(
    {
      theme: "Gruvbox Light",
      ui_font: "Inter",
      mono_font: null,
      themes: [],
    },
    root,
  );

  assert.equal(resolved.theme.name, "Gruvbox Light");
  assert.equal(root.style.colorScheme, "light");
  for (const token of COLOR_TOKENS) {
    assert.equal(vars.get(cssVar(token)), gruvboxLight.colors[token]);
  }
  assert.equal(vars.get("--font-ui"), `"Inter", ${DEFAULT_FONTS["font/ui"]}`);
  assert.equal(vars.get("--font-mono"), DEFAULT_FONTS["font/mono"]);
});

test("formatFontStack sanitizes CSS-breaking characters and falls back to the bundled fonts", () => {
  assert.equal(formatFontStack(null, "ui"), DEFAULT_FONTS["font/ui"]);
  assert.match(DEFAULT_FONTS["font/ui"], /^"Inter Variable", /);
  assert.equal(formatFontStack("   ", "mono"), DEFAULT_FONTS["font/mono"]);
  assert.equal(
    formatFontStack('JetBrains Mono; } body { color: red', "mono"),
    `"JetBrains Mono  body  color: red", ${DEFAULT_FONTS["font/mono"]}`,
  );
});

test("resolveAppearance rejects invalid stored custom themes and falls back to Ayu Dark", () => {
  const validCustom: ThemeFile = {
    name: "Midnight Custom",
    kind: "dark",
    colors: { ...DEFAULT_THEME.colors, accent: "#73B8FF" },
  };
  const missingToken = {
    name: "Broken Missing",
    kind: "dark",
    colors: { ...DEFAULT_THEME.colors },
  };
  delete (missingToken.colors as Record<string, string>)["accent"];

  const lowContrast = {
    name: "Broken AA",
    kind: "dark",
    colors: { ...DEFAULT_THEME.colors, "text/secondary": "#151922" },
  };

  const builtInCollision = {
    name: "Ayu Dark",
    kind: "dark",
    colors: { ...DEFAULT_THEME.colors },
  };

  const appearance: AppearanceView = {
    theme: "Broken AA",
    ui_font: null,
    mono_font: "Cascadia Code",
    themes: [validCustom, missingToken, lowContrast, builtInCollision],
  };

  const resolved = resolveAppearance(appearance);
  assert.equal(resolved.theme.name, "Ayu Dark");
  assert.deepEqual(
    resolved.validUserThemes.map((t) => t.name),
    ["Midnight Custom"],
  );
  assert.equal(resolved.rejectedThemes.length, 3);
  assert.equal(resolved.monoFont, `"Cascadia Code", ${DEFAULT_FONTS["font/mono"]}`);
});

test("applyLiveThemePreview falls back per-token for mid-edit incomplete hex values", () => {
  const { root, vars } = fakeRoot();
  applyLiveThemePreview(
    {
      kind: "dark",
      colors: { ...DEFAULT_THEME.colors, accent: "#12", "bg/app": "#0E1118" },
    },
    { ui_font: null, mono_font: null },
    DEFAULT_THEME,
    root,
  );
  assert.equal(vars.get("--bg-app"), "#0E1118");
  assert.equal(vars.get("--accent"), DEFAULT_THEME.colors["accent"]);
});

test("duplicateTheme copies all tokens and picks unique incremental names", () => {
  const existing = new Set(["Ayu Dark Copy", "Ayu Dark Copy 2"]);
  const copy = duplicateTheme(DEFAULT_THEME, existing);
  assert.equal(copy.name, "Ayu Dark Copy 3");
  assert.equal(copy.kind, DEFAULT_THEME.kind);
  assert.deepEqual(copy.colors, DEFAULT_THEME.colors);
  assert.notEqual(copy.colors, DEFAULT_THEME.colors);
});

test("parseThemeJson reports actionable errors for malformed, missing, AA, and collision cases", () => {
  const badSyntax = parseThemeJson("{ not valid json");
  assert.equal(badSyntax.ok, false);
  if (!badSyntax.ok) assert.ok(badSyntax.problems[0]?.startsWith("Invalid JSON:"));

  const missingColors = { ...DEFAULT_THEME.colors };
  delete (missingColors as Record<string, string>)["danger"];
  const missingResult = parseThemeJson(JSON.stringify({ name: "Test", kind: "dark", colors: missingColors }));
  assert.equal(missingResult.ok, false);
  if (!missingResult.ok) assert.ok(missingResult.problems.includes("danger: missing"));

  const lowAa = parseThemeJson(
    JSON.stringify({
      name: "Low AA",
      kind: "dark",
      colors: { ...DEFAULT_THEME.colors, "text/primary": "#1A1E26" },
    }),
  );
  assert.equal(lowAa.ok, false);
  if (!lowAa.ok) assert.ok(lowAa.problems.some((p) => p.startsWith("text/primary on bg/app")));

  const collision = parseThemeJson(JSON.stringify(DEFAULT_THEME));
  assert.equal(collision.ok, false);
  if (!collision.ok) assert.ok(collision.problems.some((p) => p.includes("built-in theme name")));

  const valid = parseThemeJson(
    JSON.stringify({
      name: "Oceanic",
      kind: "dark",
      colors: { ...DEFAULT_THEME.colors, accent: "#73b8ff" },
    }),
  );
  assert.equal(valid.ok, true);
  if (valid.ok) {
    assert.equal(valid.theme.name, "Oceanic");
    assert.equal(valid.theme.colors["accent"], "#73B8FF");
  }
});

test("themeToCssVars maps all 29 color tokens to CSS custom properties", () => {
  const vars = themeToCssVars(DEFAULT_THEME);
  assert.equal(Object.keys(vars).length, COLOR_TOKENS.length);
  assert.equal(vars["--bg-app"], DEFAULT_THEME.colors["bg/app"]);
  assert.equal(vars["--accent"], DEFAULT_THEME.colors["accent"]);
});

test("normalizeSystemFonts deduplicates, sorts, and keeps an active font if absent", () => {
  const list = normalizeSystemFonts(["Segoe UI", "inter", "Inter", "", "Consolas"], "Custom Font");
  assert.deepEqual(list, ["Consolas", "Custom Font", "inter", "Segoe UI"]);
});
