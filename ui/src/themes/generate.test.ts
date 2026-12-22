import { test } from "node:test";
import assert from "node:assert/strict";

import { hexToLch, lchToHex, type Lch } from "./color-space.ts";
import { CHECK_ICON_BACKGROUNDS, CHECK_ICON_TOKENS, HUE_BACKGROUNDS, HUE_TOKENS, REQUIRED_PAIRS, contrast, validateTheme } from "./contrast.ts";
import { generateTheme, type ThemeInputs } from "./generate.ts";
import presets from "./presets.json" with { type: "json" };
import { BUILT_IN_THEMES, COLOR_TOKENS, DEFAULT_THEME, type ColorToken, type ThemeFile } from "./tokens.ts";

const PRESETS = presets as unknown as ThemeInputs[];

/** What a generated theme promises, beyond what `validateTheme` asks of any theme. */
function failuresOf(theme: ThemeFile): string[] {
  const failures = validateTheme(theme);
  const color = (token: ColorToken) => theme.colors[token] as string;
  const atLeast = (fg: ColorToken, bg: ColorToken, min: number) => {
    const ratio = contrast(color(fg), color(bg));
    if (ratio < min) failures.push(`${fg} ${color(fg)} on ${bg} ${color(bg)}: ${ratio.toFixed(2)}:1, needs ${min}:1`);
  };
  for (const token of CHECK_ICON_TOKENS) for (const { bg } of CHECK_ICON_BACKGROUNDS) atLeast(token, bg, 3);
  for (const token of HUE_TOKENS) for (const bg of HUE_BACKGROUNDS) atLeast(token, bg, 3);
  atLeast("text/link", "bg/elevated", 4.5);
  atLeast("text/link", "bg/menu", 4.5);
  atLeast("danger", "bg/menu", 4.5);
  atLeast("text/muted", "bg/elevated", 4.5); // key chips in the Appearance dialog
  const nav = contrast(color("text/nav"), color("bg/app"));
  if (nav > contrast(color("text/muted"), color("bg/app"))) failures.push(`text/nav ${color("text/nav")} is stronger than text/muted ${color("text/muted")}`);
  return failures;
}

test("LCH conversion matches the values measured in CSS lch()", () => {
  assert.equal(lchToHex([47.918, 59.303, 288.421]), "#5E6AD2");
  assert.equal(lchToHex([100, 0, 0]), "#FFFFFF");
  assert.equal(lchToHex([0, 0, 0]), "#000000");
  for (const hex of ["#5E6AD2", "#10141C", "#FAFAFA", "#D95757"]) assert.equal(lchToHex(hexToLch(hex)), hex);
});

test("the generator stays readable over the whole range of its inputs", () => {
  const bases = { dark: [0, 5.52, 12, 18, 50], light: [50, 90, 95, 97.94, 100] } as const;
  const failures: string[] = [];
  for (const kind of ["dark", "light"] as const) {
    for (const baseLightness of bases[kind]) {
      for (let hue = 0; hue <= 330; hue += 30) {
        for (const [baseChroma, accentChroma] of [[0.4, 8], [10, 100]] as const) {
          for (const level of [0, 30, 60, 100]) {
            for (const accentLightness of [25, 55, 85]) {
              const inputs: ThemeInputs = {
                name: "Grid",
                kind,
                base: [baseLightness, baseChroma, hue],
                accent: [accentLightness, accentChroma, hue],
                contrast: level,
              };
              const found = failuresOf(generateTheme(inputs));
              if (found.length > 0) failures.push(`${JSON.stringify(inputs)}\n  ${found.join("\n  ")}`);
            }
          }
        }
      }
    }
  }
  assert.equal(failures.length, 0, `Fix the recipe in generate.ts.\n${failures.slice(0, 5).join("\n")}`);
});

test("the generator takes hex inputs", () => {
  const theme = generateTheme({ name: "Mine", kind: "dark", base: "#101418", accent: "#E6B450", contrast: 30 });
  assert.equal(theme.colors["bg/panel"], "#101418");
  assert.equal(theme.colors["accent"], "#E6B450");
  assert.deepEqual(failuresOf(theme), []);
});

for (const preset of PRESETS) {
  test(`${preset.name} is the generator applied to presets.json`, () => {
    const committed = BUILT_IN_THEMES.find((t) => t.name === preset.name);
    const expected = generateTheme(preset);
    const file = `ui/src/themes/${preset.name.toLowerCase().replaceAll(" ", "-")}.json`;
    assert.deepEqual(
      committed,
      expected,
      `${file} is generated: never edit it by hand. Replace its content with:\n${JSON.stringify(expected, null, 2)}`,
    );
    assert.deepEqual(Object.keys(expected.colors).sort(), [...COLOR_TOKENS].sort());
    assert.deepEqual(failuresOf(expected), []);
  });
}

test("Pard Dark is the default theme", () => {
  assert.equal(DEFAULT_THEME.name, "Pard Dark");
});

test("faint text is decoration and never required to read", () => {
  assert.deepEqual(
    REQUIRED_PAIRS.filter((pair) => pair.fg === "text/faint"),
    [],
    "text/faint is for decoration: text to read uses text/muted or stronger (docs/design.md).",
  );
});

test("a preset's accent moves only as far as its label needs", () => {
  const moved = (name: string) => {
    const preset = PRESETS.find((p) => p.name === name) as ThemeInputs;
    const accent = BUILT_IN_THEMES.find((t) => t.name === name)?.colors["accent"] as string;
    return { out: hexToLch(accent)[0] - (preset.accent as Lch)[0], label: generateTheme(preset).colors["accent/text"] };
  };
  assert.ok(Math.abs(moved("Pard Dark").out) < 0.5, "Pard Dark keeps the measured accent");
  const light = moved("Pard Light");
  assert.ok(light.out < 0 && light.out > -10, "Pard Light darkens its accent a little");
  assert.equal(light.label, "#FFFFFF");
  assert.ok(hexToLch(moved("Pard Ember").label as string)[0] < 20, "a light accent takes a dark label");
});
