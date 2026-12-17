import { test } from "node:test";
import assert from "node:assert/strict";

import { BUILT_IN_THEMES, COLOR_TOKENS, DEFAULT_FONTS, DEFAULT_THEME, cssVar, type ThemeFile } from "./tokens.ts";
import {
  DEFAULT_APPEARANCE,
  TOKEN_GROUPS,
  applyAppearance,
  applyLiveThemePreview,
  formatFontStack,
  normalizeSystemFonts,
  parseThemeJson,
  resolveAppearance,
  themeToCssVars,
  uniqueThemeName,
  type AppearanceView,
  type StyleTarget,
} from "./appearance.ts";
import { DERIVED_TOKENS } from "./derive.ts";
import { hexToLch } from "./color-space.ts";
import { MUTED_BACKGROUNDS, contrast } from "./contrast.ts";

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

test("TOKEN_GROUPS covers every one of the COLOR_TOKENS exactly once", () => {
  const listed = TOKEN_GROUPS.flatMap((g) => g.tokens.map((t) => t.token));
  assert.equal(listed.length, COLOR_TOKENS.length);
  assert.deepEqual([...listed].sort(), [...COLOR_TOKENS].sort());
});

test("DEFAULT_APPEARANCE matches the IPC defaults", () => {
  assert.deepEqual(DEFAULT_APPEARANCE, {
    theme: "Pard Dark",
    ui_font: null,
    mono_font: null,
    themes: [],
  });
});

test("applyAppearance sets every color token, independent fonts and colorScheme", () => {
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

test("resolveAppearance rejects invalid stored custom themes and falls back to the default theme", () => {
  const validCustom: ThemeFile = {
    name: "Midnight Custom",
    kind: "dark",
    colors: { ...DEFAULT_THEME.colors, accent: "#6B57D6" },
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
    name: "Pard Dark",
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
  assert.equal(resolved.theme.name, DEFAULT_THEME.name);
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

test("uniqueThemeName picks incremental names past built-in and custom ones", () => {
  const existing = new Set([`${DEFAULT_THEME.name} Copy`, `${DEFAULT_THEME.name} Copy 2`]);
  assert.equal(uniqueThemeName(`${DEFAULT_THEME.name} Copy`, existing), `${DEFAULT_THEME.name} Copy 3`);
  assert.equal(uniqueThemeName(DEFAULT_THEME.name, new Set()), `${DEFAULT_THEME.name} 2`);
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
      colors: { ...DEFAULT_THEME.colors, accent: "#6b57d6" },
    }),
  );
  assert.equal(valid.ok, true);
  if (valid.ok) {
    assert.equal(valid.theme.name, "Oceanic");
    assert.equal(valid.theme.colors["accent"], "#6B57D6");
  }
});

test("themeToCssVars maps every color token to CSS custom properties", () => {
  const vars = themeToCssVars(DEFAULT_THEME);
  assert.equal(Object.keys(vars).length, COLOR_TOKENS.length);
  assert.equal(vars["--bg-app"], DEFAULT_THEME.colors["bg/app"]);
  assert.equal(vars["--accent"], DEFAULT_THEME.colors["accent"]);
});

test("normalizeSystemFonts deduplicates, sorts, and keeps an active font if absent", () => {
  const list = normalizeSystemFonts(["Segoe UI", "inter", "Inter", "", "Consolas"], "Custom Font");
  assert.deepEqual(list, ["Consolas", "Custom Font", "inter", "Segoe UI"]);
});

/** A theme as saved before the newer tokens existed. */
function oldTheme(name: string, from: string): ThemeFile {
  const source = BUILT_IN_THEMES.find((t) => t.name === from) as ThemeFile;
  const colors = Object.fromEntries(Object.entries(source.colors).filter(([t]) => !(DERIVED_TOKENS as string[]).includes(t)));
  return { name, kind: source.kind, colors };
}

test("a stored theme without the newer tokens is upgraded, not rejected", () => {
  const stored = oldTheme("Mine", "Gruvbox Dark");
  const resolved = resolveAppearance({ theme: "Mine", ui_font: null, mono_font: null, themes: [stored] });
  assert.deepEqual(resolved.rejectedThemes, []);
  assert.equal(resolved.theme.name, "Mine");
  assert.deepEqual(resolved.theme.colors, BUILT_IN_THEMES.find((t) => t.name === "Gruvbox Dark")?.colors);
});

test("a derived value that cannot reach AA does not reject the stored theme", () => {
  const stored = oldTheme("Split", "Ayu Dark");
  // A black window beside a mid grey panel: no link color reads at 4.5:1 on both.
  Object.assign(stored.colors, {
    "bg/app": "#000000",
    "bg/panel": "#808080",
    "bg/elevated": "#000000",
    "text/primary": "#FFFFFF",
    "text/secondary": "#FFFFFF",
    danger: "#FF6666",
  });
  const resolved = resolveAppearance({ theme: "Split", ui_font: null, mono_font: null, themes: [stored] });
  assert.deepEqual(resolved.rejectedThemes, []);
  assert.equal(resolved.theme.name, "Split");
});

test("an upgrade does not hide the theme's own problems", () => {
  const stored = oldTheme("Faded", "Ayu Dark");
  stored.colors["text/secondary"] = "#151922";
  const resolved = resolveAppearance({ theme: "Faded", ui_font: null, mono_font: null, themes: [stored] });
  assert.equal(resolved.rejectedThemes.length, 1);
  assert.ok(resolved.rejectedThemes[0]?.problems.some((p) => p.startsWith("text/secondary on bg/app")));
});

test("overlay takes an alpha channel and no other token does", () => {
  const theme = { ...DEFAULT_THEME, name: "Mine" };
  const problems = (colors: Record<string, string>) => resolveAppearance({ theme: "Mine", ui_font: null, mono_font: null, themes: [{ ...theme, colors }] }).rejectedThemes[0]?.problems;
  assert.deepEqual(problems({ ...theme.colors, overlay: "#000000" }), ['overlay: "#000000" is not a #RRGGBBAA color']);
  assert.deepEqual(problems({ ...theme.colors, "bg/menu": "#00000066" }), ['bg/menu: "#00000066" is not a #RRGGBB color']);
});

test("a stored theme keeps its generator inputs, and loses unreadable ones only", () => {
  const generator = { base: "lch(5.52 0.4 272)", accent: "#6B57D6", contrast: 40 };
  const theme = { name: "Night", kind: "dark", colors: { ...DEFAULT_THEME.colors }, generator };
  const stored = { theme: "Night", ui_font: null, mono_font: null, themes: [theme] };
  assert.deepEqual(resolveAppearance(stored).validUserThemes[0]?.generator, generator);

  const broken = { ...theme, generator: { ...generator, contrast: 400 } };
  const resolved = resolveAppearance({ ...stored, themes: [broken] });
  assert.equal(resolved.validUserThemes[0]?.name, "Night");
  assert.equal("generator" in (resolved.validUserThemes[0] ?? {}), false);
});

/** An old theme whose muted text predates the AA rule: Gruvbox Dark's first value. */
function quietTheme(): ThemeFile {
  const theme = oldTheme("Quiet", "Gruvbox Dark");
  theme.colors["text/muted"] = "#7C6F64";
  return theme;
}

function assertReadableMuted(colors: Record<string, string>): void {
  const muted = colors["text/muted"] as string;
  for (const bg of MUTED_BACKGROUNDS) assert.ok(contrast(muted, colors[bg] as string) >= 4.5, `${muted} on ${bg}`);
  const [lightness, chroma, hue] = hexToLch(muted);
  const [oldLightness, oldChroma, oldHue] = hexToLch("#7C6F64");
  assert.ok(lightness > oldLightness, "only lighter, on a dark theme");
  assert.ok(Math.abs(chroma - oldChroma) < 1 && Math.abs(hue - oldHue) < 2, `the hue stays: ${muted}`);
}

test("an old stored theme with faint muted text is made readable, not rejected", () => {
  const resolved = resolveAppearance({ theme: "Quiet", ui_font: null, mono_font: null, themes: [quietTheme()] });
  assert.deepEqual(resolved.rejectedThemes, []);
  assertReadableMuted(resolved.theme.colors);
  assert.notEqual(resolved.theme.colors["text/faint"], resolved.theme.colors["text/muted"]);
});

test("an old stored theme gets text/nav from its lifted muted text, readable and quieter", () => {
  const resolved = resolveAppearance({ theme: "Quiet", ui_font: null, mono_font: null, themes: [quietTheme()] });
  const { "text/nav": nav, "text/muted": muted, "bg/app": app } = resolved.theme.colors as Record<string, string>;
  assert.ok(nav !== undefined && muted !== undefined && app !== undefined);
  assert.ok(contrast(nav, app) >= 4.5, `${nav} on ${app}`);
  assert.ok(contrast(nav, app) < contrast(muted, app), "quieter than the lifted muted text, not than the old one");
});

test("an old theme JSON is upgraded on import as a stored one is", () => {
  const imported = parseThemeJson(JSON.stringify(quietTheme()));
  assert.equal(imported.ok, true, imported.ok ? "" : imported.problems.join("\n"));
  if (!imported.ok) return;
  assert.deepEqual(Object.keys(imported.theme.colors).sort(), [...COLOR_TOKENS].sort());
  assertReadableMuted(imported.theme.colors);
});

test("a theme with every token is held to the muted pairs, not rewritten", () => {
  const gruvbox = BUILT_IN_THEMES.find((t) => t.name === "Gruvbox Dark") as ThemeFile;
  const theme = { name: "Quiet", kind: "dark", colors: { ...gruvbox.colors, "text/muted": "#7C6F64" } };
  const imported = parseThemeJson(JSON.stringify(theme));
  assert.equal(imported.ok, false);
  if (!imported.ok) assert.ok(imported.problems.some((p) => p.startsWith("text/muted on bg/selected")));
});
