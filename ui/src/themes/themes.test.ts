import { test } from "node:test";
import assert from "node:assert/strict";

import { BUILT_IN_THEMES, COLOR_TOKENS, SHADOW_TOKENS, SHADOWS, applyTheme, cssVar, type ThemeFile } from "./tokens.ts";
import { contrast, validateTheme } from "./contrast.ts";
import { applyAppearance, applyLiveThemePreview } from "./appearance.ts";

/** The CSS variables `apply` sets. */
function varsSetBy(apply: (root: HTMLElement) => void): Map<string, string> {
  const vars = new Map<string, string>();
  apply({ style: { setProperty: (name: string, value: string) => vars.set(name, value), colorScheme: "" } } as unknown as HTMLElement);
  return vars;
}

for (const theme of BUILT_IN_THEMES) {
  test(`${theme.name} has every shadow token, however it is applied`, () => {
    for (const vars of [
      varsSetBy((root) => applyTheme(theme, root)),
      varsSetBy((root) => applyAppearance({ theme: theme.name, ui_font: null, mono_font: null, themes: [] }, root)),
      varsSetBy((root) => applyLiveThemePreview(theme, { ui_font: null, mono_font: null }, theme, root)),
    ]) {
      for (const token of SHADOW_TOKENS) {
        assert.ok(SHADOWS[theme.kind][token], token);
        assert.equal(vars.get(cssVar(token)), SHADOWS[theme.kind][token], token);
      }
    }
  });
}

test("a custom theme takes the shadows of its family, light or dark", () => {
  for (const base of BUILT_IN_THEMES) {
    const mine = { name: "Mine", kind: base.kind, colors: base.colors };
    const vars = varsSetBy((root) => applyLiveThemePreview(mine, { ui_font: null, mono_font: null }, undefined, root));
    assert.equal(vars.get("--shadow-menu"), SHADOWS[base.kind]["shadow/menu"]);
  }
  assert.notEqual(SHADOWS.dark["shadow/menu"], SHADOWS.light["shadow/menu"]);
});

for (const theme of BUILT_IN_THEMES) {
  test(`${theme.name} has exact tokens and passes AA`, () => {
    const known = new Set<string>(COLOR_TOKENS);
    assert.deepEqual(Object.keys(theme.colors).filter((t) => !known.has(t)), []);
    assert.deepEqual(validateTheme(theme), []);
  });
}

test("contrast matches the WCAG reference values", () => {
  assert.equal(contrast("#000000", "#FFFFFF").toFixed(2), "21.00");
  assert.equal(contrast("#777777", "#FFFFFF").toFixed(2), "4.48");
});

test("an imported theme with a missing token is rejected, naming the token", () => {
  const colors = { ...(BUILT_IN_THEMES[0] as ThemeFile).colors };
  delete colors["accent"];
  const problems = validateTheme({ name: "Mine", kind: "dark", colors });
  assert.deepEqual(problems, ["accent: missing"]);
});

test("an imported theme below AA is rejected, naming the pair", () => {
  const base = BUILT_IN_THEMES[0] as ThemeFile;
  const problems = validateTheme({
    name: "Low contrast",
    kind: "dark",
    colors: { ...base.colors, "text/secondary": "#30343C" },
  });
  assert.ok(problems.some((p) => p.startsWith("text/secondary on bg/app")), problems.join("\n"));
});

test("the focus-ring exemption only covers the two light themes it names", () => {
  const ayuLight = BUILT_IN_THEMES.find((t) => t.name === "Ayu Light") as ThemeFile;
  const problems = validateTheme({ ...ayuLight, name: "Ayu Light copy" });
  assert.ok(problems.some((p) => p.startsWith("accent on bg/app (focus ring)")), problems.join("\n"));
});

test("spoofing an exempt built-in name with different colors does not bypass the focus-ring AA check", () => {
  const ayuLight = BUILT_IN_THEMES.find((t) => t.name === "Ayu Light") as ThemeFile;
  const problems = validateTheme({
    ...ayuLight,
    name: "Ayu Light",
    colors: { ...ayuLight.colors, accent: "#F5F5F5" },
  });
  assert.ok(problems.some((p) => p.startsWith("accent on bg/app (focus ring)")), problems.join("\n"));
});

test("empty name and invalid kind are rejected", () => {
  const base = BUILT_IN_THEMES[0] as ThemeFile;
  const problems = validateTheme({ name: "   ", kind: "midnight", colors: base.colors });
  assert.ok(problems.some((p) => p.startsWith("name:")), problems.join("\n"));
  assert.ok(problems.some((p) => p.startsWith("kind:")), problems.join("\n"));
});

test("missing token does not hide AA contrast failures on other valid pairs", () => {
  const base = BUILT_IN_THEMES[0] as ThemeFile;
  const colors: Record<string, string> = { ...base.colors, "text/secondary": "#1A1E26" };
  delete colors["check/queued"];
  const problems = validateTheme({ name: "Partial", kind: "dark", colors });
  assert.ok(problems.includes("check/queued: missing"), problems.join("\n"));
  assert.ok(problems.some((p) => p.startsWith("text/secondary on bg/app")), problems.join("\n"));
});

/**
 * Check icons carry meaning (passed, failed, running, queued), so they need 3:1 against every
 * background they sit on (WCAG 1.4.11). Built-in themes only: imported themes keep validating
 * against REQUIRED_PAIRS, so this adds no rule to the import policy.
 * Where the icons sit: pull request rows and detail, linked checks in the issue side panel (bg/app,
 * bg/hover, bg/selected for the active row) and the actions badge dot (bg/elevated).
 * `check/skipped` is left out on purpose: it is the muted "nothing ran" sign, like text/muted.
 */
const MEANINGFUL_CHECK_TOKENS = ["check/success", "check/failure", "check/running", "check/queued", "pr/merged"] as const;
const CHECK_ICON_BACKGROUNDS = [
  { bg: "bg/app", where: "list, detail and side panel" },
  { bg: "bg/hover", where: "hovered pull request row" },
  { bg: "bg/selected", where: "active pull request row" },
  { bg: "bg/elevated", where: "actions badge" },
] as const;

for (const theme of BUILT_IN_THEMES) {
  test(`${theme.name} check icons reach 3:1 on every background they sit on`, () => {
    const file = `ui/src/themes/${theme.name.toLowerCase().replaceAll(" ", "-")}.json`;
    const way = theme.kind === "light" ? "Darken" : "Lighten";
    const failures: string[] = [];
    for (const token of MEANINGFUL_CHECK_TOKENS) {
      for (const { bg, where } of CHECK_ICON_BACKGROUNDS) {
        const fg = theme.colors[token] as string;
        const ratio = contrast(fg, theme.colors[bg] as string);
        if (ratio < 3) {
          failures.push(
            `${token} ${fg} on ${bg} (${where}): ${ratio.toFixed(2)}:1, needs 3:1. ` +
              `${way} ${token} in ${file}, keeping its hue.`,
          );
        }
      }
    }
    assert.deepEqual(failures, []);
  });
}
