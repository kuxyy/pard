// A whole theme from three inputs: the panel color (base), the accent and a contrast from 0 to 100.
// All arithmetic is in CIE LCH (color-space.ts). The "Pard" built-ins are this function applied to
// presets.json.
//
// Inputs are clamped to what stays readable: base lightness 0-18 in dark themes and 90-100 in
// light ones, base chroma up to 10. Everything takes the base hue with very little chroma.
//
//   s = (min(contrast, 30) + max(contrast - 30, 0) / 4) / 30     surfaces barely grow past 30
//   f = k * (contrast + 0.4 * max(contrast - 30, 0)) / 10        borders keep growing; k .8 dark, .9 light
//
// Surfaces: lightness = base + offset * s (table SURFACES). bg/panel is the base; bg/app (window,
// sidebar) is the darkest; elevated, menu, hover and active step away from it. A highlighted menu
// item steps away from bg/menu, not from the panel. bg/selected is the only accent tint.
// Borders: three levels, base + offset * f (table BORDERS): none is visible at contrast 0.
// Text: four levels of fixed lightness (table TEXT); muted and faint gain with contrast. The first
// three are then moved until they read at 4.5:1 (muted on MUTED_BACKGROUNDS); faint is decoration
// and stays as it falls.
// Accent: the input, its lightness moved only as far as needed for a label on it (4.5:1) and for
// the focus ring on bg/app (3:1). The label is white when that moves the accent by 10 or less,
// and otherwise whichever of white and near black moves it less. danger is the red family treated
// the same way, at 4.5:1 on bg/app and bg/menu because it is also error text.
// Status, priority and check icons: one hue per family (FAMILIES), moved until 3:1 on every
// background of CHECK_ICON_BACKGROUNDS. Neutral signs reuse the text levels.

import { HUE_BACKGROUNDS, CHECK_ICON_BACKGROUNDS, MUTED_BACKGROUNDS, PROSE_BACKGROUNDS, SYNTAX_BACKGROUNDS, contrast } from "./contrast.ts";
import { hexToLch, lchToHex, mixHex, nearestLightness, type Lch } from "./color-space.ts";
import { OVERLAY, accentHover, hueColors, navText, proseText, readableText, syntaxColors } from "./derive.ts";
import type { ColorToken, ThemeFile } from "./tokens.ts";

/** `#RRGGBB`, or `[lightness, chroma, hue]` when hex would lose the hue of a near grey. */
export type ColorInput = string | Lch;

export interface ThemeInputs {
  name: string;
  kind: ThemeFile["kind"];
  base: ColorInput;
  accent: ColorInput;
  contrast: number;
}

/** Offsets per unit of `s`: [lightness in dark, lightness in light, chroma]. */
const SURFACES = {
  "bg/app": [-3.25, -3.5, 0],
  "bg/panel": [0, 0, 0],
  "bg/elevated": [4.125, 8, 0.5],
  "bg/menu": [8, 8, 0.5],
  "bg/hover": [4.25, -3.5, 0.5],
  "bg/active": [9.25, -8.5, 1],
} as const;
/** Lightness of a highlighted menu item, away from bg/menu: [dark, light, chroma]. */
const HOVER_MENU = [9, -5, 0.5] as const;
/** Selection: [lightness offset in dark, in light, share of the accent chroma in dark, in light]. */
const SELECTED = [6.6, -5.9, 0.3, 0.12] as const;
/** Offsets per unit of `f`: [lightness in dark, lightness in light]. */
const BORDERS = {
  "border/subtle": [2, -1],
  "border/default": [4, -3.5],
  "border/strong": [5, -5],
} as const;
/** Lightness as [at contrast 0, at contrast 100], per kind. */
const TEXT = {
  "text/primary": { dark: [100, 100], light: [9.79, 9.79] },
  "text/secondary": { dark: [90.45, 90.45], light: [19.59, 19.59] },
  "text/muted": { dark: [58, 72], light: [43, 29] },
  "text/faint": { dark: [31, 53], light: [68, 52] },
} as const;

const FAMILIES = {
  purple: [48, 59, 288],
  blue: [70, 55, 267],
  green: [60, 64, 142],
  yellow: [80, 90, 85],
  orange: [66, 80, 48],
  red: [58, 73, 29],
} as const satisfies Record<string, Lch>;

const ICONS = {
  "status/in-progress": "yellow",
  "status/done": "green",
  "priority/urgent": "red",
  "priority/high": "orange",
  "check/success": "green",
  "check/failure": "red",
  "check/running": "blue",
  "check/queued": "yellow",
  "pr/merged": "purple",
} as const;

function clamp(value: number, low: number, high: number): number {
  return Math.min(high, Math.max(low, value));
}

function toLch(color: ColorInput): Lch {
  return typeof color === "string" ? hexToLch(color) : color;
}

/** How far a fill may move in lightness to keep a white label. */
const WHITE_LABEL_REACH = 10;

/** `color` moved in lightness until it has `min` contrast on every background. */
function readable(color: Lch, backgrounds: readonly string[], min: number): string {
  const found = nearestLightness(color, (hex) => backgrounds.every((bg) => contrast(hex, bg) >= min));
  return found ? found.hex : lchToHex(color);
}

/** A filled color and the label on it (see the recipe above). */
function solid(color: Lch, windows: readonly string[], windowMin: number): { fill: string; label: string } {
  const hue = color[2];
  const labels = [lchToHex([100, 5, hue]), lchToHex([5, 5, hue])];
  const options = labels.flatMap((label) => {
    const found = nearestLightness(
      color,
      (hex) => contrast(label, hex) >= 4.5 && windows.every((window) => contrast(hex, window) >= windowMin),
    );
    return found ? [{ fill: found.hex, label, moved: found.moved }] : [];
  });
  const white = options.find((option) => option.label === labels[0] && option.moved <= WHITE_LABEL_REACH);
  const best = white ?? options.sort((a, b) => a.moved - b.moved)[0];
  return best ?? { fill: lchToHex(color), label: labels[0] as string };
}

export function generateTheme(inputs: ThemeInputs): ThemeFile {
  const { name, kind } = inputs;
  const dark = kind === "dark";
  const pick = <T>(inDark: T, inLight: T): T => (dark ? inDark : inLight);

  const [baseL, baseC, hue] = toLch(inputs.base);
  const lightness = clamp(baseL, pick(0, 90), pick(18, 100));
  const chroma = clamp(baseC, 0, 10);
  const accent = toLch(inputs.accent);
  const level = clamp(inputs.contrast, 0, 100);
  const s = (Math.min(level, 30) + Math.max(level - 30, 0) / 4) / 30;
  const f = (pick(0.8, 0.9) * (level + 0.4 * Math.max(level - 30, 0))) / 10;

  const colors = {} as Record<ColorToken, string>;

  for (const [token, [inDark, inLight, addedChroma]] of Object.entries(SURFACES)) {
    colors[token as ColorToken] = lchToHex([lightness + pick(inDark, inLight) * s, chroma + addedChroma * s, hue]);
  }
  const menu = clamp(lightness + pick(SURFACES["bg/menu"][0], SURFACES["bg/menu"][1]) * s, 0, 100);
  colors["bg/hover-menu"] = lchToHex([
    menu + pick(HOVER_MENU[0], HOVER_MENU[1]) * s,
    chroma + (SURFACES["bg/menu"][2] + HOVER_MENU[2]) * s,
    hue,
  ]);
  colors["bg/selected"] = lchToHex([
    lightness + pick(SELECTED[0], SELECTED[1]) * s,
    accent[1] * pick(SELECTED[2], SELECTED[3]),
    accent[2],
  ]);
  colors["bg/selected-rest"] = mixHex(colors["bg/panel"], colors["bg/selected"], 0.5);
  for (const [token, [inDark, inLight]] of Object.entries(BORDERS)) {
    colors[token as ColorToken] = lchToHex([lightness + pick(inDark, inLight) * f, chroma + 0.5 * f, hue]);
  }

  const textChroma = Math.min(chroma + 0.8, chroma / 2 + 1);
  const text = (token: keyof typeof TEXT): Lch => {
    const [low, high] = TEXT[token][kind];
    return [low + ((high - low) * level) / 100, textChroma, hue];
  };
  const everywhere = [colors["bg/app"], colors["bg/panel"], colors["bg/elevated"], colors["bg/menu"]];
  colors["text/primary"] = readable(text("text/primary"), everywhere, 4.5);
  colors["text/secondary"] = readable(text("text/secondary"), everywhere, 4.5);
  colors["text/muted"] = readable(text("text/muted"), MUTED_BACKGROUNDS.map((bg) => colors[bg]), 4.5);
  colors["text/prose"] = proseText(colors["text/secondary"], colors["text/muted"], PROSE_BACKGROUNDS.map((bg) => colors[bg]));
  colors["text/faint"] = lchToHex(text("text/faint"));
  colors["text/nav"] = navText(colors["text/muted"], colors["bg/app"]);

  const primary = solid(accent, [colors["bg/app"]], 3);
  colors.accent = primary.fill;
  colors["accent/text"] = primary.label;
  colors["accent/hover"] = accentHover(hexToLch(primary.fill), kind);
  colors["text/link"] = readableText([pick(57, 45), Math.min(70, accent[1] * 1.18), accent[2]], everywhere);
  const danger = solid(FAMILIES.red, [colors["bg/app"], colors["bg/menu"]], 4.5);
  colors.danger = danger.fill;
  colors["danger/text"] = danger.label;

  const iconBackgrounds = CHECK_ICON_BACKGROUNDS.map(({ bg }) => colors[bg]);
  for (const [token, family] of Object.entries(ICONS)) {
    colors[token as ColorToken] = readable(FAMILIES[family], iconBackgrounds, 3);
  }
  colors["status/todo"] = colors["text/primary"];
  colors["priority/medium"] = colors["text/secondary"];
  for (const token of ["status/backlog", "status/canceled", "priority/low", "check/skipped"] as const) {
    colors[token] = colors["text/muted"];
  }

  Object.assign(colors, syntaxColors(SYNTAX_BACKGROUNDS.map((bg) => colors[bg]), colors["text/muted"]));

  Object.assign(colors, hueColors(HUE_BACKGROUNDS.map((bg) => colors[bg])));

  colors.overlay = OVERLAY[kind];
  return { name, kind, colors };
}
