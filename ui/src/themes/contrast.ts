// Theme validation (docs/design.md › Themes): every token present and AA contrast on the
// pairs the UI depends on. Used for built-in themes in tests and for imported themes in the app.

import { COLOR_TOKENS, type ThemeFile } from "./tokens.ts";

const HEX = /^#[0-9A-Fa-f]{6}$/;

/** Text needs 4.5:1; non-text indicators (focus ring) need 3:1. */
interface Pair {
  fg: string;
  bg: string;
  min: number;
  use: string;
}

export const REQUIRED_PAIRS: readonly Pair[] = [
  { fg: "text/primary", bg: "bg/app", min: 4.5, use: "main text" },
  { fg: "text/primary", bg: "bg/elevated", min: 4.5, use: "main text in menus" },
  { fg: "text/secondary", bg: "bg/app", min: 4.5, use: "supporting text" },
  { fg: "text/secondary", bg: "bg/elevated", min: 4.5, use: "supporting text in menus" },
  { fg: "accent/text", bg: "accent", min: 4.5, use: "primary button label" },
  { fg: "danger/text", bg: "danger", min: 4.5, use: "destructive button label" },
  { fg: "danger", bg: "bg/app", min: 4.5, use: "error text" },
  { fg: "accent", bg: "bg/app", min: 3, use: "focus ring" },
];

/**
 * Exceptions decided by the owner, each with its reason (AGENTS.md: exceptions go in place).
 * The focus ring stays `accent` in every theme (docs/design.md › Focus ring, 2026-12-09),
 * although it is below 3:1 in the two light themes below.
 */
const EXEMPT: ReadonlyArray<{ theme: string; fg: string; bg: string }> = [
  { theme: "Ayu Light", fg: "accent", bg: "bg/app" },
  { theme: "Gruvbox Light", fg: "accent", bg: "bg/app" },
];

function channel(c: number): number {
  const s = c / 255;
  return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
}

function luminance(hex: string): number {
  const n = Number.parseInt(hex.slice(1), 16);
  return 0.2126 * channel((n >> 16) & 255) + 0.7152 * channel((n >> 8) & 255) + 0.0722 * channel(n & 255);
}

/** WCAG 2 contrast ratio between two `#RRGGBB` colors. */
export function contrast(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x) as [number, number];
  return (hi + 0.05) / (lo + 0.05);
}

/** Returns one message per problem, naming the token; an empty list means the theme is valid. */
export function validateTheme(theme: ThemeFile): string[] {
  const problems: string[] = [];
  for (const token of COLOR_TOKENS) {
    const value = theme.colors[token];
    if (value === undefined) problems.push(`${token}: missing`);
    else if (!HEX.test(value)) problems.push(`${token}: "${value}" is not a #RRGGBB color`);
  }
  if (problems.length > 0) return problems;

  for (const pair of REQUIRED_PAIRS) {
    const exempt = EXEMPT.some((e) => e.theme === theme.name && e.fg === pair.fg && e.bg === pair.bg);
    if (exempt) continue;
    const ratio = contrast(theme.colors[pair.fg] as string, theme.colors[pair.bg] as string);
    if (ratio < pair.min) {
      problems.push(`${pair.fg} on ${pair.bg} (${pair.use}): ${ratio.toFixed(2)}:1, needs ${pair.min}:1`);
    }
  }
  return problems;
}
