import ayuDark from "../src/themes/ayu-dark.json" with { type: "json" };
import ayuLight from "../src/themes/ayu-light.json" with { type: "json" };
import ayuMirage from "../src/themes/ayu-mirage.json" with { type: "json" };
import gruvboxDark from "../src/themes/gruvbox-dark.json" with { type: "json" };
import gruvboxLight from "../src/themes/gruvbox-light.json" with { type: "json" };

/** The built-in themes, for tests that compare computed colors with their tokens. */
export const THEMES = [ayuDark, ayuMirage, ayuLight, gruvboxDark, gruvboxLight];

/** `#RRGGBB` as computed styles write it. */
export function rgb(hex: string): string {
  const [r, g, b] = [1, 3, 5].map((at) => Number.parseInt(hex.slice(at, at + 2), 16));
  return `rgb(${r}, ${g}, ${b})`;
}
