// Semantic tokens (docs/design.md, ADR-0009). Every color and font in the UI comes from here:
// ESLint forbids literal colors outside src/themes/.

import pardDark from "./pard-dark.json" with { type: "json" };
import pardLight from "./pard-light.json" with { type: "json" };
import pardEmber from "./pard-ember.json" with { type: "json" };
import pardTide from "./pard-tide.json" with { type: "json" };
import ayuDark from "./ayu-dark.json" with { type: "json" };
import ayuMirage from "./ayu-mirage.json" with { type: "json" };
import ayuLight from "./ayu-light.json" with { type: "json" };
import gruvboxDark from "./gruvbox-dark.json" with { type: "json" };
import gruvboxLight from "./gruvbox-light.json" with { type: "json" };
import shadows from "./shadows.json" with { type: "json" };

export const COLOR_TOKENS = [
  "bg/app",
  "bg/panel",
  "bg/elevated",
  "bg/menu",
  "bg/hover",
  "bg/active",
  "bg/hover-menu",
  "bg/selected",
  "bg/selected-rest",
  "text/primary",
  "text/secondary",
  "text/prose",
  "text/muted",
  "text/faint",
  "text/nav",
  "text/link",
  "border/subtle",
  "border/default",
  "border/strong",
  "accent",
  "accent/text",
  "accent/hover",
  "overlay",
  "danger",
  "danger/text",
  "status/backlog",
  "status/todo",
  "status/in-progress",
  "status/done",
  "status/canceled",
  "priority/urgent",
  "priority/high",
  "priority/medium",
  "priority/low",
  "check/success",
  "check/failure",
  "check/running",
  "check/skipped",
  "check/queued",
  "pr/merged",
  "syntax/keyword",
  "syntax/string",
  "syntax/number",
  "syntax/function",
  "syntax/type",
  "syntax/comment",
  "hue/red",
  "hue/orange",
  "hue/yellow",
  "hue/green",
  "hue/teal",
  "hue/blue",
  "hue/purple",
  "hue/pink",
] as const;

export type ColorToken = (typeof COLOR_TOKENS)[number];

/** Tokens painted over content: written `#RRGGBBAA`. Every other token is opaque `#RRGGBB`. */
export const ALPHA_TOKENS: ReadonlySet<ColorToken> = new Set(["overlay"]);

/**
 * Elevation (docs/design.md › Shadows). A shadow is not part of a theme file and not editable: a
 * theme takes its family's, light or dark, so imported and custom themes always have one.
 */
export const SHADOW_TOKENS = [
  "shadow/raised", "shadow/control", "shadow/primary", "shadow/tooltip", "shadow/menu", "shadow/dialog", "shadow/on-image", "shadow/vignette", "shadow/ring",
] as const;

export type ShadowToken = (typeof SHADOW_TOKENS)[number];

export const SHADOWS: Record<ThemeFile["kind"], Record<ShadowToken, string>> = shadows;

/** A theme as stored on disk or imported by the user: unchecked until `validateTheme` passes. */
export interface ThemeFile {
  name: string;
  kind: "light" | "dark";
  colors: Record<string, string>;
}

export const BUILT_IN_THEMES: readonly ThemeFile[] = [
  pardDark as ThemeFile,
  pardLight as ThemeFile,
  pardEmber as ThemeFile,
  pardTide as ThemeFile,
  ayuDark as ThemeFile,
  ayuMirage as ThemeFile,
  ayuLight as ThemeFile,
  gruvboxDark as ThemeFile,
  gruvboxLight as ThemeFile,
];

export const DEFAULT_THEME: ThemeFile = pardDark as ThemeFile;

/** The two font tokens. Bundled defaults: Inter and Geist Mono (imported by base.css). */
export const DEFAULT_FONTS = {
  "font/ui": '"Inter Variable", "SF Pro Text", "Segoe UI Variable", "Segoe UI", system-ui, sans-serif',
  "font/mono": '"Geist Mono Variable", ui-monospace, monospace',
} as const;

/** `bg/app` becomes `--bg-app`. */
export function cssVar(token: string): string {
  return `--${token.replaceAll("/", "-")}`;
}

/** Sets the shadows of the theme's family as CSS variables. */
export function applyShadows(
  kind: ThemeFile["kind"],
  root: { style: { setProperty(name: string, value: string): void } },
): void {
  for (const token of SHADOW_TOKENS) root.style.setProperty(cssVar(token), SHADOWS[kind][token]);
}

/** Sets every token as a CSS variable on `root`. Call only with a theme that passed `validateTheme`. */
export function applyTheme(theme: ThemeFile, root: HTMLElement = document.documentElement): void {
  for (const token of COLOR_TOKENS) {
    const value = theme.colors[token];
    if (value !== undefined) root.style.setProperty(cssVar(token), value);
  }
  applyShadows(theme.kind, root);
  for (const [token, value] of Object.entries(DEFAULT_FONTS)) {
    root.style.setProperty(cssVar(token), value);
  }
  root.style.colorScheme = theme.kind;
}
