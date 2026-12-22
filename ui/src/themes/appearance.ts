// Appearance state, validation, JSON import, font stacks and live application (ADR-0009).
import type { AppearanceView_Serialize, UserThemeView_Serialize } from "../ipc/bindings.ts";

import {
  BUILT_IN_THEMES,
  COLOR_TOKENS,
  applyShadows,
  DEFAULT_FONTS,
  DEFAULT_THEME,
  cssVar,
  type ColorToken,
  type ThemeFile,
} from "./tokens.ts";
import { auditTheme, isValidColor, type ThemeAudit } from "./contrast.ts";
import { deriveMissingTokens } from "./derive.ts";
import { readGenerator, type CustomTheme } from "./generator-editor.ts";

export type { CustomTheme };
export type UserThemeView = UserThemeView_Serialize;
export type AppearanceView = AppearanceView_Serialize;

export const DEFAULT_APPEARANCE: AppearanceView = {
  theme: DEFAULT_THEME.name,
  ui_font: null,
  mono_font: null,
  themes: [],
};

export interface StyleTarget {
  style: {
    setProperty(name: string, value: string): void;
    colorScheme: string;
  };
}

export interface TokenDescriptor {
  token: ColorToken;
  role: string;
}

export interface TokenGroup {
  id: string;
  label: string;
  tokens: readonly TokenDescriptor[];
}

/** Every semantic color token, grouped for the Appearance theme editor (docs/design.md). */
export const TOKEN_GROUPS: readonly TokenGroup[] = [
  {
    id: "surfaces",
    label: "Surfaces",
    tokens: [
      { token: "bg/app", role: "Window background" },
      { token: "bg/panel", role: "Sidebar, panels" },
      { token: "bg/elevated", role: "Palette, modal, group header" },
      { token: "bg/menu", role: "Menus, popovers" },
      { token: "bg/hover", role: "Hovered row or control" },
      { token: "bg/active", role: "Current sidebar item, pressed control" },
      { token: "bg/hover-menu", role: "Highlighted menu item" },
      { token: "bg/selected", role: "Selected row or item under the pointer" },
      { token: "bg/selected-rest", role: "Selected row or item at rest" },
      { token: "overlay", role: "Scrim behind a dialog" },
    ],
  },
  {
    id: "text",
    label: "Text",
    tokens: [
      { token: "text/primary", role: "Main text" },
      { token: "text/secondary", role: "Supporting text, metadata" },
      { token: "text/prose", role: "Body of descriptions and comments" },
      { token: "text/muted", role: "Quiet text: counts, dates, navigation" },
      { token: "text/faint", role: "Placeholder, disabled, separators" },
      { token: "text/nav", role: "Sidebar text at rest" },
      { token: "text/link", role: "Links" },
    ],
  },
  {
    id: "borders",
    label: "Borders",
    tokens: [
      { token: "border/subtle", role: "Panel edge, separators" },
      { token: "border/default", role: "Dividers, subtle outlines" },
      { token: "border/strong", role: "Field and dialog outlines" },
    ],
  },
  {
    id: "actions",
    label: "Actions",
    tokens: [
      { token: "accent", role: "Primary action, focus ring" },
      { token: "accent/hover", role: "Hovered primary action" },
      { token: "accent/text", role: "Text on accent" },
      { token: "danger", role: "Destructive action, error" },
      { token: "danger/text", role: "Text on danger" },
    ],
  },
  {
    id: "status",
    label: "Status icons",
    tokens: [
      { token: "status/backlog", role: "Backlog" },
      { token: "status/todo", role: "Todo" },
      { token: "status/in-progress", role: "In progress" },
      { token: "status/done", role: "Done" },
      { token: "status/canceled", role: "Canceled" },
      { token: "pr/merged", role: "Merged pull request" },
    ],
  },
  {
    id: "priority",
    label: "Priority icons",
    tokens: [
      { token: "priority/urgent", role: "Urgent" },
      { token: "priority/high", role: "High" },
      { token: "priority/medium", role: "Medium" },
      { token: "priority/low", role: "Low" },
    ],
  },
  {
    id: "checks",
    label: "Checks and runs",
    tokens: [
      { token: "check/success", role: "Passed check" },
      { token: "check/failure", role: "Failed check" },
      { token: "check/running", role: "Running check" },
      { token: "check/skipped", role: "Skipped check" },
      { token: "check/queued", role: "Queued check" },
    ],
  },
  {
    id: "syntax",
    label: "Code",
    tokens: [
      { token: "syntax/keyword", role: "Keyword" },
      { token: "syntax/string", role: "String" },
      { token: "syntax/number", role: "Number" },
      { token: "syntax/function", role: "Function" },
      { token: "syntax/type", role: "Type" },
      { token: "syntax/comment", role: "Comment" },
    ],
  },
  {
    id: "hues",
    label: "Project and view colors",
    tokens: [
      { token: "hue/red", role: "Red" },
      { token: "hue/orange", role: "Orange" },
      { token: "hue/yellow", role: "Yellow" },
      { token: "hue/green", role: "Green" },
      { token: "hue/teal", role: "Teal" },
      { token: "hue/blue", role: "Blue" },
      { token: "hue/purple", role: "Purple" },
      { token: "hue/pink", role: "Pink" },
    ],
  },
];

const BUILT_IN_NAMES_LOWER = new Set(BUILT_IN_THEMES.map((t) => t.name.toLowerCase()));

export function isBuiltInThemeName(name: string): boolean {
  return BUILT_IN_NAMES_LOWER.has(name.trim().toLowerCase());
}

/** Strips characters that could break a CSS font-family declaration and quotes the family name. */
export function sanitizeFontName(font: string | null | undefined): string | null {
  if (typeof font !== "string") return null;
  const cleaned = font.replace(/[\r\n;{}]/g, "").trim();
  return cleaned.length > 0 ? cleaned : null;
}

/** Builds a CSS font-family value, falling back to the bundled Inter / Geist Mono stack. */
export function formatFontStack(font: string | null | undefined, kind: "ui" | "mono"): string {
  const fallback = kind === "ui" ? DEFAULT_FONTS["font/ui"] : DEFAULT_FONTS["font/mono"];
  const cleaned = sanitizeFontName(font);
  if (!cleaned) return fallback;
  const escaped = cleaned.replaceAll("\\", "\\\\").replaceAll('"', '\\"');
  return `"${escaped}", ${fallback}`;
}

/**
 * Validates a custom user theme: runs full token & WCAG AA contrast audit and rejects
 * collisions with built-in theme names (which prevents spoofing built-in exemptions).
 */
export function auditUserTheme(theme: UserThemeView): ThemeAudit {
  const audit = auditTheme(theme);
  const problems = [...audit.problems];
  if (typeof theme.name === "string" && isBuiltInThemeName(theme.name)) {
    problems.unshift({
      kind: "meta",
      message: `name: "${theme.name.trim()}" is a built-in theme name; choose a distinct custom name`,
    });
  }
  return { valid: problems.length === 0, problems };
}

/** Normalizes a validated theme into a clean `CustomTheme` containing only canonical tokens. */
function normalizeTheme(theme: UserThemeView): CustomTheme {
  const colors: Record<string, string> = {};
  for (const token of COLOR_TOKENS) {
    colors[token] = (theme.colors[token] as string).toUpperCase();
  }
  const generator = readGenerator(theme.generator);
  return {
    name: theme.name.trim(),
    kind: theme.kind as "light" | "dark",
    colors,
    ...(generator && { generator }),
  };
}

/** An older theme, stored or imported, with what it lacks (derive.ts). */
function upgradeTheme(theme: UserThemeView): { theme: UserThemeView; derived: ReadonlySet<ColorToken> } {
  if ((theme.kind !== "light" && theme.kind !== "dark") || !theme.colors || typeof theme.colors !== "object") {
    return { theme, derived: new Set() };
  }
  const { colors, derived } = deriveMissingTokens(theme.colors as Record<string, string>, theme.kind);
  return { theme: { ...theme, colors }, derived };
}

/** Upgrades an older theme and audits it: it is never rejected because of a value derived for it. */
function auditUpgraded(candidate: UserThemeView): { theme: UserThemeView; problems: ThemeAudit["problems"] } {
  const { theme, derived } = upgradeTheme(candidate);
  const problems = auditUserTheme(theme).problems.filter(
    (p) => !(p.kind === "contrast" && [p.token, p.bgToken].some((token) => token && derived.has(token))),
  );
  return { theme, problems };
}

export interface RejectedStoredTheme {
  name: string;
  problems: string[];
}

export interface ResolvedAppearance {
  theme: ThemeFile;
  uiFont: string;
  monoFont: string;
  validUserThemes: CustomTheme[];
  rejectedThemes: RejectedStoredTheme[];
}

/**
 * Validates stored appearance data: upgrades themes saved without the newer tokens, rejects any invalid user themes (missing tokens, bad hex,
 * invalid kind, built-in name collision, or AA contrast failure) and falls back to the default theme
 * if the selected theme is missing or invalid.
 */
export function resolveAppearance(appearance: AppearanceView | null | undefined): ResolvedAppearance {
  const raw = appearance ?? DEFAULT_APPEARANCE;
  const validUserThemes: CustomTheme[] = [];
  const rejectedThemes: RejectedStoredTheme[] = [];
  const seenCustomNames = new Set<string>();

  if (Array.isArray(raw.themes)) {
    for (const candidate of raw.themes) {
      if (!candidate || typeof candidate !== "object") {
        rejectedThemes.push({ name: "(unnamed)", problems: ["theme entry is not an object"] });
        continue;
      }
      const { theme: upgraded, problems } = auditUpgraded(candidate);
      if (problems.length > 0) {
        rejectedThemes.push({
          name: typeof candidate.name === "string" && candidate.name.trim() ? candidate.name.trim() : "(unnamed)",
          problems: problems.map((p) => p.message),
        });
        continue;
      }
      const normalized = normalizeTheme(upgraded);
      const key = normalized.name.toLowerCase();
      if (seenCustomNames.has(key)) {
        rejectedThemes.push({
          name: normalized.name,
          problems: [`name: duplicate custom theme "${normalized.name}"`],
        });
        continue;
      }
      seenCustomNames.add(key);
      validUserThemes.push(normalized);
    }
  }

  const wanted = typeof raw.theme === "string" ? raw.theme.trim() : "";
  const matchedBuiltIn = BUILT_IN_THEMES.find((t) => t.name === wanted);
  const matchedUser = matchedBuiltIn ? undefined : validUserThemes.find((t) => t.name === wanted);
  const theme = matchedBuiltIn ?? matchedUser ?? DEFAULT_THEME;

  return {
    theme,
    uiFont: formatFontStack(raw.ui_font, "ui"),
    monoFont: formatFontStack(raw.mono_font, "mono"),
    validUserThemes,
    rejectedThemes,
  };
}

/**
 * Applies a persisted or draft `AppearanceView` to `root` (defaults to `document.documentElement`).
 * Invalid stored themes are rejected; missing or invalid active themes fall back to the default theme.
 */
export function applyAppearance(
  appearance: AppearanceView | null | undefined,
  root: StyleTarget = document.documentElement,
): ResolvedAppearance {
  const resolved = resolveAppearance(appearance);
  for (const token of COLOR_TOKENS) {
    const value = resolved.theme.colors[token];
    if (value !== undefined) root.style.setProperty(cssVar(token), value);
  }
  root.style.setProperty(cssVar("font/ui"), resolved.uiFont);
  root.style.setProperty(cssVar("font/mono"), resolved.monoFont);
  applyShadows(resolved.theme.kind, root);
  root.style.colorScheme = resolved.theme.kind;
  return resolved;
}

/**
 * Live-previews an in-progress theme edit on `root`, falling back per-token to `fallback`
 * whenever a hex input is mid-edit and temporarily incomplete.
 */
export function applyLiveThemePreview(
  editing: Pick<UserThemeView, "kind" | "colors">,
  fonts: { ui_font: string | null; mono_font: string | null },
  fallback: ThemeFile = DEFAULT_THEME,
  root: StyleTarget = document.documentElement,
): void {
  for (const token of COLOR_TOKENS) {
    const candidate = editing.colors[token];
    const value = isValidColor(token, candidate) ? candidate : fallback.colors[token];
    if (value !== undefined) root.style.setProperty(cssVar(token), value);
  }
  root.style.setProperty(cssVar("font/ui"), formatFontStack(fonts.ui_font, "ui"));
  root.style.setProperty(cssVar("font/mono"), formatFontStack(fonts.mono_font, "mono"));
  const kind = editing.kind === "light" || editing.kind === "dark" ? editing.kind : fallback.kind;
  applyShadows(kind, root);
  root.style.colorScheme = kind;
}

/** Maps a theme's color tokens to CSS custom property declarations for miniature preview cards. */
export function themeToCssVars(
  theme: Pick<UserThemeView, "colors">,
  fallback: ThemeFile = DEFAULT_THEME,
): Record<string, string> {
  const vars: Record<string, string> = {};
  for (const token of COLOR_TOKENS) {
    const candidate = theme.colors[token];
    const value = isValidColor(token, candidate) ? candidate : fallback.colors[token];
    if (value !== undefined) vars[cssVar(token)] = value;
  }
  return vars;
}

/** `base`, numbered until no built-in or custom theme has the name. */
export function uniqueThemeName(base: string, existingNames: ReadonlySet<string>): string {
  const taken = new Set([...BUILT_IN_NAMES_LOWER, ...Array.from(existingNames, (n) => n.trim().toLowerCase())]);
  let name = base;
  let suffix = 2;
  while (taken.has(name.toLowerCase())) {
    name = `${base} ${suffix}`;
    suffix += 1;
  }
  return name;
}

export type ThemeImportResult =
  | { ok: true; theme: ThemeFile }
  | { ok: false; problems: string[] };

/**
 * Parses and validates an imported theme JSON string.
 * Reports actionable errors for malformed JSON, invalid structure, missing/malformed tokens,
 * built-in name collisions, and WCAG AA contrast failures.
 */
export function parseThemeJson(raw: string): ThemeImportResult {
  const trimmed = raw.trim();
  if (!trimmed) {
    return { ok: false, problems: ["Paste a theme JSON object or choose a .json file to import."] };
  }

  let parsed: unknown;
  try {
    parsed = JSON.parse(trimmed);
  } catch (err) {
    const detail = err instanceof Error ? err.message : "malformed syntax";
    return { ok: false, problems: [`Invalid JSON: ${detail}`] };
  }

  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
    return { ok: false, problems: ['Theme JSON must be an object with "name", "kind" ("light" or "dark"), and "colors".'] };
  }

  const obj = parsed as Record<string, unknown>;
  const candidate: UserThemeView = {
    name: typeof obj["name"] === "string" ? obj["name"] : "",
    kind: typeof obj["kind"] === "string" ? obj["kind"] : String(obj["kind"] ?? ""),
    colors:
      obj["colors"] && typeof obj["colors"] === "object" && !Array.isArray(obj["colors"])
        ? (obj["colors"] as Record<string, string>)
        : (null as unknown as Record<string, string>),
  };

  const { theme, problems } = auditUpgraded(candidate);
  if (problems.length > 0) {
    return { ok: false, problems: problems.map((p) => p.message) };
  }

  return { ok: true, theme: normalizeTheme(theme) };
}

/** Deduplicates and sorts system font names, keeping an active font visible even if missing. */
export function normalizeSystemFonts(fonts: readonly string[], currentFont: string | null): string[] {
  const seen = new Set<string>();
  const result: string[] = [];
  for (const font of fonts) {
    const cleaned = sanitizeFontName(font);
    if (!cleaned) continue;
    const key = cleaned.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    result.push(cleaned);
  }
  const active = sanitizeFontName(currentFont);
  if (active && !seen.has(active.toLowerCase())) {
    result.push(active);
  }
  result.sort((a, b) => a.localeCompare(b, "en", { sensitivity: "base" }));
  return result;
}
