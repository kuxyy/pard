import { test } from "node:test";
import assert from "node:assert/strict";

import { BUILT_IN_THEMES, COLOR_TOKENS, type ThemeFile } from "./tokens.ts";
import { contrast, validateTheme } from "./contrast.ts";

for (const theme of BUILT_IN_THEMES) {
  test(`${theme.name} has every token and passes AA`, () => {
    assert.deepEqual(validateTheme(theme), []);
  });

  test(`${theme.name} has no unknown token`, () => {
    const known = new Set<string>(COLOR_TOKENS);
    assert.deepEqual(Object.keys(theme.colors).filter((t) => !known.has(t)), []);
  });
}

test("contrast matches the WCAG reference values", () => {
  assert.equal(contrast("#000000", "#FFFFFF").toFixed(2), "21.00");
  assert.equal(contrast("#777777", "#FFFFFF").toFixed(2), "4.48");
  // Ayu Dark text/primary on bg/app, as recorded in docs/design.md.
  assert.equal(contrast("#BFBDB6", "#10141C").toFixed(2), "9.81");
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
