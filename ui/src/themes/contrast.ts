// Theme validation (docs/design.md › Themes): every token present and AA contrast on the
// pairs the UI depends on. Used for built-in themes in tests and for imported/stored themes in the app.

import { ALPHA_TOKENS, BUILT_IN_THEMES, COLOR_TOKENS, type ColorToken, type ThemeFile } from "./tokens.ts";

const HEX = /^#[0-9A-Fa-f]{6}$/;
const HEX_ALPHA = /^#[0-9A-Fa-f]{8}$/;

/** Text needs 4.5:1; non-text indicators (focus ring) need 3:1. */
interface Pair {
  fg: ColorToken;
  bg: ColorToken;
  min: number;
  use: string;
}

/**
 * `text/muted` is quiet text people read (counts, dates, navigation), so it passes AA on every
 * surface it sits on. Decoration (placeholders, disabled, separators) is `text/faint`, which has
 * no pair. The generator and the upgrade of older themes (derive.ts) read this list too.
 */
export const MUTED_BACKGROUNDS = [
  "bg/app",
  "bg/panel",
  "bg/hover",
  "bg/selected",
  "bg/selected-rest",
  "bg/active",
  "bg/menu",
  "bg/hover-menu",
] as const satisfies readonly ColorToken[];

/** The surfaces a code block sits on: the app, the panel, a comment's card, the inside of a <details> and its own fill. */
export const SYNTAX_BACKGROUNDS = ["bg/app", "bg/panel", "bg/elevated", "bg/hover", "bg/active"] as const satisfies readonly ColorToken[];

/**
 * The surfaces rich text sits on: the app, the panel, a comment's card and the inside of a <details>.
 * `text/prose` is its body text, a step quieter than `text/secondary` so code (in `text/primary`) stands out.
 */
export const PROSE_BACKGROUNDS = ["bg/app", "bg/panel", "bg/elevated", "bg/hover"] as const satisfies readonly ColorToken[];
export const SYNTAX_FOREGROUNDS = [
  "syntax/keyword",
  "syntax/string",
  "syntax/number",
  "syntax/function",
  "syntax/type",
  "syntax/comment",
] as const satisfies readonly ColorToken[];

/**
 * The colors a project or a view draws its icon in (ADR-0009). An icon is not text, so 3:1
 * (WCAG 1.4.11) on every background an icon sits on. Built-in and generated themes only (a test),
 * as for CHECK_ICON_TOKENS: an imported theme is never refused over a color its author did not write.
 */
export const HUE_TOKENS = [
  "hue/red",
  "hue/orange",
  "hue/yellow",
  "hue/green",
  "hue/teal",
  "hue/blue",
  "hue/purple",
  "hue/pink",
] as const satisfies readonly ColorToken[];
export const HUE_BACKGROUNDS = [
  "bg/app",
  "bg/panel",
  "bg/menu",
  "bg/hover",
  "bg/active",
  "bg/hover-menu",
  "bg/selected",
  "bg/selected-rest",
] as const satisfies readonly ColorToken[];

export const REQUIRED_PAIRS: readonly Pair[] = [
  { fg: "text/primary", bg: "bg/app", min: 4.5, use: "main text" },
  { fg: "text/primary", bg: "bg/elevated", min: 4.5, use: "main text in menus" },
  { fg: "text/secondary", bg: "bg/app", min: 4.5, use: "supporting text" },
  { fg: "text/secondary", bg: "bg/elevated", min: 4.5, use: "supporting text in menus" },
  { fg: "text/primary", bg: "bg/menu", min: 4.5, use: "menu item" },
  { fg: "text/secondary", bg: "bg/menu", min: 4.5, use: "supporting text in a menu" },
  ...PROSE_BACKGROUNDS.map((bg): Pair => ({ fg: "text/prose", bg, min: 4.5, use: "rich text body" })),
  ...MUTED_BACKGROUNDS.map((bg): Pair => ({ fg: "text/muted", bg, min: 4.5, use: "quiet text" })),
  { fg: "text/primary", bg: "bg/active", min: 4.5, use: "hovered or current sidebar item" },
  { fg: "text/nav", bg: "bg/app", min: 4.5, use: "sidebar text at rest" },
  { fg: "text/link", bg: "bg/app", min: 4.5, use: "link" },
  { fg: "text/link", bg: "bg/panel", min: 4.5, use: "link in the content panel" },
  { fg: "accent/text", bg: "accent", min: 4.5, use: "primary button label" },
  { fg: "danger/text", bg: "danger", min: 4.5, use: "destructive button label" },
  { fg: "danger", bg: "bg/app", min: 4.5, use: "error text" },
  { fg: "accent", bg: "bg/app", min: 3, use: "focus ring" },
  ...SYNTAX_FOREGROUNDS.flatMap((fg) =>
    SYNTAX_BACKGROUNDS.map((bg): Pair => ({ fg, bg, min: 4.5, use: "code in a code block" })),
  ),
];

/**
 * Check icons carry meaning (passed, failed, running, queued, merged), so they need 3:1 against
 * every background they sit on (WCAG 1.4.11): pull request rows and detail, linked checks in the
 * issue side panel (bg/app, bg/hover, bg/selected for the active row) and the actions badge dot
 * (bg/elevated). Built-in and generated themes only (a test): imported themes keep validating
 * against REQUIRED_PAIRS, so this adds no rule to the import policy.
 * `check/skipped` is left out on purpose: it is the quiet "nothing ran" sign.
 */
export const CHECK_ICON_TOKENS = ["check/success", "check/failure", "check/running", "check/queued", "pr/merged"] as const;
export const CHECK_ICON_BACKGROUNDS = [
  { bg: "bg/app", where: "list, detail and side panel" },
  { bg: "bg/hover", where: "hovered pull request row" },
  { bg: "bg/selected", where: "active pull request row" },
  { bg: "bg/selected-rest", where: "resting selected row" },
  { bg: "bg/elevated", where: "actions badge" },
] as const;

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

/** Whether `value` is how `token` is written (see ALPHA_TOKENS). */
export function isValidColor(token: ColorToken, value: unknown): value is string {
  return ALPHA_TOKENS.has(token) ? typeof value === "string" && HEX_ALPHA.test(value) : isValidHex(value);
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
    problems.push({ kind: "meta", message: "colors: must be an object mapping every color token to a hex color" });
    return { valid: false, problems };
  }

  for (const token of COLOR_TOKENS) {
    const value = Object.prototype.hasOwnProperty.call(colors, token) ? colors[token] : undefined;
    if (value === undefined) {
      problems.push({ kind: "token", token, message: `${token}: missing` });
    } else if (!isValidColor(token, value)) {
      const format = ALPHA_TOKENS.has(token) ? "#RRGGBBAA" : "#RRGGBB";
      problems.push({ kind: "token", token, message: `${token}: "${String(value)}" is not a ${format} color` });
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
