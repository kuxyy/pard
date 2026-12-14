// The custom theme being edited in Appearance: what the generator was given, the colors it made,
// and whether a color was since edited by hand. The colors themselves come only from
// `generateTheme` (generate.ts).
import type { ThemeGeneratorView, UserThemeView_Serialize as UserThemeView } from "../ipc/bindings.ts";
import { hexToLch, lchToHex } from "./color-space.ts";
import { isValidColor } from "./contrast.ts";
import { generateTheme, type ColorInput } from "./generate.ts";
import presets from "./presets.json" with { type: "json" };
import { COLOR_TOKENS, type ColorToken, type ThemeFile } from "./tokens.ts";

/**
 * The stored inputs. A color is `#RRGGBB`, or `lch(L C H)` for one hex cannot hold: a preset's
 * near grey would lose its hue.
 */
export type ThemeGenerator = ThemeGeneratorView;

/** A theme the user made, with its generator inputs while no color was edited by hand. */
export type CustomTheme = ThemeFile & { generator?: ThemeGenerator };

export interface ThemeDraft {
  name: string;
  kind: ThemeFile["kind"];
  colors: Record<string, string>;
  /** `null` for a theme that was never generated: it has only the color by color editor. */
  generator: ThemeGenerator | null;
  /** A color was edited by hand, so the inputs no longer describe the theme. */
  detached: boolean;
}

export function encodeColor(color: ColorInput): string {
  return typeof color === "string" ? color.toUpperCase() : `lch(${color.join(" ")})`;
}

/** A stored color as `generateTheme` takes it, or `null` when it is neither form or out of range. */
export function decodeColor(text: string): ColorInput | null {
  if (/^#[0-9a-f]{6}$/i.test(text)) return text;
  const parts = /^lch\(([^)]*)\)$/.exec(text)?.[1]?.trim().split(/\s+/).map(Number);
  if (parts?.length !== 3 || !parts.every(Number.isFinite)) return null;
  const [lightness, chroma] = parts as [number, number, number];
  if (lightness < 0 || lightness > 100 || chroma < 0) return null;
  return parts as unknown as ColorInput;
}

/** A stored color as `#RRGGBB`, for the color picker and the hex field. */
export function colorAsHex(text: string): string {
  const color = decodeColor(text);
  if (color === null) return "";
  return typeof color === "string" ? color.toUpperCase() : lchToHex(color);
}

/** Stored inputs, checked: anything else leaves the theme to the color by color editor. */
export function readGenerator(value: unknown): ThemeGenerator | null {
  if (!value || typeof value !== "object") return null;
  const { base, accent, contrast } = value as Record<string, unknown>;
  if (typeof base !== "string" || decodeColor(base) === null) return null;
  if (typeof accent !== "string" || decodeColor(accent) === null) return null;
  if (typeof contrast !== "number" || !Number.isInteger(contrast) || contrast < 0 || contrast > 100) return null;
  return { base, accent, contrast };
}

/** The inputs a built-in theme was generated from, if it was (presets.json). */
export function presetGenerator(themeName: string): ThemeGenerator | null {
  const preset = presets.find((entry) => entry.name === themeName);
  if (!preset) return null;
  return {
    base: encodeColor(preset.base as unknown as ColorInput),
    accent: encodeColor(preset.accent as unknown as ColorInput),
    contrast: preset.contrast,
  };
}

/** Switching kind mirrors the base's lightness: a dark theme's base is dark, a light one's light. */
function baseFor(kind: ThemeFile["kind"], base: string): string {
  const color = decodeColor(base);
  if (color === null) return base;
  const [lightness, chroma, hue] = typeof color === "string" ? hexToLch(color) : color;
  const fits = kind === "dark" ? lightness <= 50 : lightness >= 50;
  return fits ? base : lchToHex([100 - lightness, chroma, hue]);
}

/** The draft with `generator` in its controls and the colors it gives. */
function generated(draft: ThemeDraft, generator: ThemeGenerator): ThemeDraft {
  const theme = generateTheme({
    name: draft.name,
    kind: draft.kind,
    base: decodeColor(generator.base) ?? "",
    accent: decodeColor(generator.accent) ?? "",
    contrast: generator.contrast,
  });
  return { ...draft, generator, detached: false, colors: theme.colors };
}

/** A new theme from the Pard preset of `kind`. */
export function newDraft(name: string, kind: ThemeFile["kind"]): ThemeDraft {
  const preset = presetGenerator(kind === "dark" ? "Pard Dark" : "Pard Light") as ThemeGenerator;
  return generated({ name, kind, colors: {}, generator: preset, detached: false }, preset);
}

/** `theme` opened as it is stored: its colors stay until a control or a field changes them. */
export function editDraft(theme: CustomTheme): ThemeDraft {
  return {
    name: theme.name,
    kind: theme.kind,
    colors: { ...theme.colors },
    generator: readGenerator(theme.generator),
    detached: false,
  };
}

/** A copy of `source` named `name`; a preset brings the inputs it was generated from. */
export function duplicateDraft(source: CustomTheme, name: string): ThemeDraft {
  const draft = editDraft(source);
  return { ...draft, name, generator: draft.generator ?? presetGenerator(source.name) };
}

/** Moves a generator control. Without effect on a theme whose colors were edited by hand. */
export function setInputs(draft: ThemeDraft, change: Partial<ThemeGenerator>): ThemeDraft {
  if (draft.generator === null || draft.detached) return draft;
  return generated(draft, { ...draft.generator, ...change });
}

export function setKind(draft: ThemeDraft, kind: ThemeFile["kind"]): ThemeDraft {
  if (kind === draft.kind) return draft;
  if (draft.generator === null) return { ...draft, kind };
  const generator = { ...draft.generator, base: baseFor(kind, draft.generator.base) };
  return draft.detached ? { ...draft, kind, generator } : generated({ ...draft, kind }, generator);
}

/** Writes one color by hand, which detaches the theme from the generator. */
export function setColor(draft: ThemeDraft, token: ColorToken, value: string): ThemeDraft {
  return { ...draft, colors: { ...draft.colors, [token]: value }, detached: draft.generator !== null };
}

/** Drops the hand edits and takes the colors from the generator again. */
export function reattach(draft: ThemeDraft): ThemeDraft {
  return draft.generator === null ? draft : generated(draft, draft.generator);
}

/** What the draft stores: inputs go along only while they still describe the colors. */
export function savedTheme(draft: ThemeDraft): UserThemeView {
  const colors: Record<string, string> = {};
  for (const token of COLOR_TOKENS) {
    const value = draft.colors[token];
    if (isValidColor(token, value)) colors[token] = value.toUpperCase();
  }
  const theme = { name: draft.name.trim(), kind: draft.kind, colors };
  return draft.generator === null || draft.detached ? theme : { ...theme, generator: draft.generator };
}
