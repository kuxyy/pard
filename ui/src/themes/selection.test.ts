import { test } from "node:test";
import assert from "node:assert/strict";

import { hexToLch } from "./color-space.ts";
import { CHECK_ICON_BACKGROUNDS, MUTED_BACKGROUNDS } from "./contrast.ts";
import { deriveMissingTokens } from "./derive.ts";
import { generateTheme, type ThemeInputs } from "./generate.ts";
import presets from "./presets.json" with { type: "json" };
import { BUILT_IN_THEMES, type ThemeFile } from "./tokens.ts";

// A selection rests dimmer (bg/selected-rest) and lights up to bg/selected under the pointer.

/** Distance in CIE Lab between two colors. */
function distance(a: string, b: string): number {
  const lab = (hex: string) => {
    const [l, c, h] = hexToLch(hex);
    const rad = (h * Math.PI) / 180;
    return [l, c * Math.cos(rad), c * Math.sin(rad)];
  };
  const [x, y] = [lab(a), lab(b)];
  return Math.hypot((x[0] ?? 0) - (y[0] ?? 0), (x[1] ?? 0) - (y[1] ?? 0), (x[2] ?? 0) - (y[2] ?? 0));
}

function dimmerProblem(name: string, colors: Record<string, string>): string | null {
  const panel = colors["bg/panel"];
  const lit = colors["bg/selected"];
  const rest = colors["bg/selected-rest"];
  if (!panel || !lit || !rest) return `${name}: lacks bg/panel, bg/selected or bg/selected-rest`;
  const [restAway, litAway] = [distance(rest, panel), distance(lit, panel)];
  if (!(restAway > 0 && restAway < litAway)) {
    return `${name}: bg/selected-rest ${rest} is ${restAway.toFixed(2)} from bg/panel, bg/selected ${lit} is ${litAway.toFixed(2)}`;
  }
  return null;
}

const generated: ThemeFile[] = (presets as unknown as ThemeInputs[]).map((inputs) => generateTheme(inputs));

test("every built-in and generated theme rests its selection dimmer than it lights up", () => {
  const problems = [...BUILT_IN_THEMES, ...generated]
    .map((theme) => dimmerProblem(theme.name, theme.colors as Record<string, string>))
    .filter((p) => p !== null);
  assert.deepEqual(problems, []);
});

test("a theme written before the resting selection gets it from its panel and selection", () => {
  for (const theme of BUILT_IN_THEMES) {
    const older = Object.fromEntries(Object.entries(theme.colors).filter(([token]) => token !== "bg/selected-rest"));
    const { colors, derived } = deriveMissingTokens(older, theme.kind);
    assert.ok(derived.has("bg/selected-rest"), `${theme.name} derives bg/selected-rest`);
    assert.equal(dimmerProblem(theme.name, colors), null);
  }
});

test("quiet text and check icons are held to the resting selection too", () => {
  assert.ok((MUTED_BACKGROUNDS as readonly string[]).includes("bg/selected-rest"));
  assert.ok(CHECK_ICON_BACKGROUNDS.some(({ bg }) => (bg as string) === "bg/selected-rest"));
});
