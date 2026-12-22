import { test } from "node:test";
import assert from "node:assert/strict";
import { HUES, hueColor, hueLabel } from "./hues.ts";
import { BUILT_IN_THEMES, type ColorToken } from "../themes/tokens.ts";
import { contrast } from "../themes/contrast.ts";
import { deriveMissingTokens } from "../themes/derive.ts";

/** Every surface a project or view icon is drawn on: panel, sidebar, menus, hovered and selected rows. */
const UNDER_ICONS = ["bg/app", "bg/panel", "bg/menu", "bg/hover", "bg/active", "bg/hover-menu", "bg/selected", "bg/selected-rest"] as const;

test("a known color is a theme token, and anything else draws as if there were none", () => {
  assert.equal(hueColor("red"), "var(--hue-red)");
  assert.equal(hueColor("turquoise"), undefined);
  assert.equal(hueColor("toString"), undefined);
  assert.equal(hueColor(null), undefined);
  assert.equal(hueColor(undefined), undefined);
  assert.deepEqual(HUES.map(hueLabel), ["Red", "Orange", "Yellow", "Green", "Teal", "Blue", "Purple", "Pink"]);
});

/** CIE Lab distance: about 2 is the smallest difference a person sees side by side. */
function distance(a: string, b: string): number {
  const lab = (hex: string) => {
    const [r = 0, g = 0, bl = 0] = [1, 3, 5].map((at) => {
      const c = parseInt(hex.slice(at, at + 2), 16) / 255;
      return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
    });
    const f = (t: number) => (t > 216 / 24389 ? Math.cbrt(t) : ((24389 / 27) * t + 16) / 116);
    const x = f((0.4124 * r + 0.3576 * g + 0.1805 * bl) / 0.95047);
    const y = f(0.2126 * r + 0.7152 * g + 0.0722 * bl);
    const z = f((0.0193 * r + 0.1192 * g + 0.9505 * bl) / 1.08883);
    return [116 * y - 16, 500 * (x - y), 200 * (y - z)] as const;
  };
  const [p, q] = [lab(a), lab(b)];
  return Math.hypot(p[0] - q[0], p[1] - q[1], p[2] - q[2]);
}

for (const theme of BUILT_IN_THEMES) {
  test(`${theme.name}: every color shows on every surface, and no two look alike`, () => {
    // As shipped, and as pard derives it for a custom theme saved before the tokens existed.
    const old = Object.fromEntries(Object.entries(theme.colors).filter(([token]) => !token.startsWith("hue/")));
    for (const colors of [theme.colors, deriveMissingTokens(old, theme.kind).colors] as Record<ColorToken, string>[]) {
      for (const hue of HUES) {
        const color = colors[`hue/${hue}`];
        assert.match(color, /^#[0-9A-Fa-f]{6}$/, `hue/${hue}`);
        for (const under of UNDER_ICONS) {
          assert.ok(contrast(color, colors[under]) >= 3, `hue/${hue} on ${under}: ${contrast(color, colors[under]).toFixed(2)}`);
        }
        for (const other of HUES) {
          if (other <= hue) continue;
          const apart = distance(color, colors[`hue/${other}`]);
          assert.ok(apart > 15, `${hue} and ${other} look alike (${apart.toFixed(1)})`);
        }
      }
    }
  });
}
