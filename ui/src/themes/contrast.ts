// Theme validation (docs/design.md › Themes): every token present and AA contrast on the
// pairs the UI depends on. Used for built-in themes in tests and for imported/stored themes in the app.

import { BUILT_IN_THEMES, COLOR_TOKENS, type ColorToken, type ThemeFile } from "./tokens.ts";

const HEX = /^#[0-9A-Fa-f]{6}$/;

/** Text needs 4.5:1; non-text indicators (focus ring) need 3:1. */
interface Pair {
  fg: ColorToken;
  bg: ColorToken;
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
 * although it is below 3:1 in the two built-in light themes below.
 * Matching both theme name AND exact built-in pair colors prevents a user theme named
 * "Ayu Light" from bypassing the focus-ring contrast check with arbitrary colors.
 */
const EXEMPT: ReadonlyArray<{ theme: string; fg: ColorToken; bg: ColorToken; fgHex: string; bgHex: string }> = [
  "Ayu Light",
  "Gruvbox Light",
].flatMap((name) => {
  const builtIn = BUILT_IN_THEMES.find((t) => t.name === name);
  if (!builtIn) return [];
  const fgHex = builtIn.colors["accent"];
  const bgHex = builtIn.colors["bg/app"];
  if (!fgHex || !bgHex) return [];
  return [{ theme: name, fg: "accent" as ColorToken, bg: "bg/app" as ColorToken, fgHex, bgHex }];
});

export interface ThemeProblem {
  kind: "meta" | "token" | "contrast";
  message: string;
  token?: ColorToken;
  bgToken?: ColorToken;
  ratio?: number;
  min?: number;
}

export interface ThemeAudit {
  valid: boolean;
  problems: ThemeProblem[];
}

export function isValidHex(value: unknown): value is string {
  return typeof value === "string" && HEX.test(value);
}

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

/** Structured validation for built-in, stored and user-edited themes. */
export function auditTheme(theme: Pick<ThemeFile, "name" | "colors"> & { kind: string }): ThemeAudit {
  const problems: ThemeProblem[] = [];

  if (typeof theme.name !== "string" || theme.name.trim().length === 0) {
    problems.push({ kind: "meta", message: "name: must be a non-empty string" });
  }
  if (theme.kind !== "light" && theme.kind !== "dark") {
    problems.push({ kind: "meta", message: `kind: "${String(theme.kind)}" must be "light" or "dark"` });
  }

  const colors = theme.colors && typeof theme.colors === "object" && !Array.isArray(theme.colors) ? theme.colors : null;
  if (!colors) {
    problems.push({ kind: "meta", message: "colors: must be an object mapping every color token to a #RRGGBB hex value" });
    return { valid: false, problems };
  }

  for (const token of COLOR_TOKENS) {
    const value = Object.prototype.hasOwnProperty.call(colors, token) ? colors[token] : undefined;
    if (value === undefined) {
      problems.push({ kind: "token", token, message: `${token}: missing` });
    } else if (!isValidHex(value)) {
      problems.push({ kind: "token", token, message: `${token}: "${String(value)}" is not a #RRGGBB color` });
    }
  }

  for (const pair of REQUIRED_PAIRS) {
    const fgValue = Object.prototype.hasOwnProperty.call(colors, pair.fg) ? colors[pair.fg] : undefined;
    const bgValue = Object.prototype.hasOwnProperty.call(colors, pair.bg) ? colors[pair.bg] : undefined;
    if (!isValidHex(fgValue) || !isValidHex(bgValue)) continue;

    const exempt = EXEMPT.some(
      (e) =>
        e.theme === theme.name &&
        e.fg === pair.fg &&
        e.bg === pair.bg &&
        e.fgHex.toUpperCase() === fgValue.toUpperCase() &&
        e.bgHex.toUpperCase() === bgValue.toUpperCase(),
    );
    if (exempt) continue;

    const ratio = contrast(fgValue, bgValue);
    if (ratio < pair.min) {
      problems.push({
        kind: "contrast",
        token: pair.fg,
        bgToken: pair.bg,
        ratio,
        min: pair.min,
        message: `${pair.fg} on ${pair.bg} (${pair.use}): ${ratio.toFixed(2)}:1, needs ${pair.min}:1`,
      });
    }
  }

  return { valid: problems.length === 0, problems };
}

/** Returns one message per problem, naming the token; an empty list means the theme is valid. */
export function validateTheme(theme: Pick<ThemeFile, "name" | "colors"> & { kind: string }): string[] {
  return auditTheme(theme).problems.map((p) => p.message);
}
