import { BUILT_IN_THEMES, type ColorToken } from "../src/themes/tokens.ts";

/** The built-in themes, for tests that compare computed colors with their tokens. */
export const THEMES = BUILT_IN_THEMES.map((theme) => ({ name: theme.name, kind: theme.kind, colors: theme.colors as Record<ColorToken, string> }));

/** `#RRGGBB` as computed styles write it. */
export function rgb(hex: string): string {
  const [r, g, b] = [1, 3, 5].map((at) => Number.parseInt(hex.slice(at, at + 2), 16));
  return `rgb(${r}, ${g}, ${b})`;
}
