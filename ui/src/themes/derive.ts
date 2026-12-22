// Tokens added after themes could already be written by hand: bg/menu, bg/active, bg/selected-rest,
// bg/hover-menu,
// border/subtle, text/faint, text/nav, text/link, accent/hover and overlay. A theme without them gets them
// from the tokens it has, by the rule below. The same rule wrote them into the Ayu and Gruvbox
// files (a test compares), and upgrades a stored or imported user theme (appearance.ts).
//
// A theme that old also predates the AA rule for text/muted: where its muted text does not read on
// MUTED_BACKGROUNDS, only its lightness moves, to the nearest value that does.
//
//   bg/menu        bg/elevated
//   bg/active      halfway from bg/hover to bg/selected
//   bg/selected-rest  halfway from bg/panel to bg/selected: a selection at rest, which lights up
//                  to bg/selected under the pointer
//   bg/hover-menu  bg/hover
//   border/subtle  halfway from bg/panel to border/default
//   text/prose     halfway from text/secondary to text/muted, and where that reads under 4.5:1 on a
//                  surface rich text sits on (PROSE_BACKGROUNDS) the nearest lightness that does
//   text/faint     text/muted, a quarter of the way to bg/app (decoration, never text to read)
//   text/nav       text/muted, 16% of the way to bg/app, and where that reads under 4.5:1 on bg/app the
//                  nearest lightness that does; never stronger than text/muted (the sidebar's resting text)
//   text/link      accent, lightness moved until 4.5:1 on bg/app and bg/panel
//   accent/hover   accent, lighter in dark themes and darker in light ones
//   overlay        black behind dialogs, weaker in light themes
//   syntax/*       the color of code in a code block (keyword, string, number, function, type), a family
//                  hue moved in lightness until 4.5:1 on every surface code sits on (SYNTAX_BACKGROUNDS);
//                  syntax/comment is text/muted, moved the same way
//   hue/*          the color of a project's or a view's icon, a family hue moved in lightness only until
//                  3:1 on every background an icon sits on (HUE_BACKGROUNDS)

import { HUE_BACKGROUNDS, MUTED_BACKGROUNDS, PROSE_BACKGROUNDS, SYNTAX_BACKGROUNDS, contrast, isValidHex } from "./contrast.ts";
import { hexToLch, lchToHex, mixHex, nearestLightness, type Lch } from "./color-space.ts";
import type { ColorToken, ThemeFile } from "./tokens.ts";

type Kind = ThemeFile["kind"];

export const OVERLAY: Record<Kind, string> = { dark: "#00000066", light: "#00000040" };

export function accentHover([l, c, h]: Lch, kind: Kind): string {
  return lchToHex(kind === "dark" ? [l + 4.5, c + 1.8, h] : [l - 6, c - 2, h]);
}

/** `color` as text: the nearest lightness that reads at 4.5:1 on every background, if any does. */
export function readableText(color: Lch, backgrounds: readonly string[]): string {
  const found = nearestLightness(color, (hex) => backgrounds.every((bg) => contrast(hex, bg) >= 4.5));
  return found ? found.hex : lchToHex(color);
}

/** The sidebar's resting text: quieter than `muted`, still 4.5:1 on `app`, never stronger than `muted`. */
export function navText(muted: string, app: string): string {
  const mixed = mixHex(muted, app, 0.16);
  const nav = contrast(mixed, app) >= 4.5 ? mixed : readableText(hexToLch(mixed), [app]);
  return contrast(nav, app) > contrast(muted, app) ? muted : nav;
}

/** Rich text's body: halfway from `secondary` to `muted`, moved in lightness until it reads on `backgrounds`. */
export function proseText(secondary: string, muted: string, backgrounds: readonly string[]): string {
  return readableText(hexToLch(mixHex(secondary, muted, 0.5)), backgrounds);
}

/** The hue (and a starting lightness and chroma) of each token of code, as LCH. */
const SYNTAX_FAMILIES = {
  "syntax/keyword": [48, 59, 288],
  "syntax/string": [60, 64, 142],
  "syntax/number": [66, 80, 48],
  "syntax/function": [70, 55, 267],
  "syntax/type": [80, 70, 85],
} as const satisfies Record<string, Lch>;

/** The colors of code for the surfaces given, in the order of SYNTAX_BACKGROUNDS. */
export function syntaxColors(backgrounds: readonly string[], muted: string): Record<string, string> {
  const colors: Record<string, string> = {};
  for (const [token, lch] of Object.entries(SYNTAX_FAMILIES)) colors[token] = readableText(lch, backgrounds);
  colors["syntax/comment"] = readableText(hexToLch(muted), backgrounds);
  return colors;
}

/** The hue of each icon color (and the lightness and chroma it starts from), as LCH. */
const HUE_FAMILIES = {
  "hue/red": [58, 68, 30],
  "hue/orange": [68, 72, 57],
  "hue/yellow": [80, 72, 88],
  "hue/green": [66, 56, 140],
  "hue/teal": [68, 40, 196],
  "hue/blue": [62, 52, 268],
  "hue/purple": [56, 62, 308],
  "hue/pink": [66, 60, 352],
} as const satisfies Record<string, Lch>;

/** The icon colors for the backgrounds given (HUE_BACKGROUNDS): each at 3:1 on all of them, if any lightness is. */
export function hueColors(backgrounds: readonly string[]): Record<string, string> {
  const colors: Record<string, string> = {};
  for (const [token, lch] of Object.entries(HUE_FAMILIES)) {
    const found = nearestLightness(lch, (hex) => backgrounds.every((bg) => contrast(hex, bg) >= 3));
    colors[token] = found ? found.hex : lchToHex(lch);
  }
  return colors;
}

interface Derivation {
  from: readonly ColorToken[];
  to: (sources: string[], kind: Kind) => string;
}

const DERIVATIONS = {
  "bg/menu": { from: ["bg/elevated"], to: ([elevated]) => elevated as string },
  "bg/active": { from: ["bg/hover", "bg/selected"], to: ([hover, selected]) => mixHex(hover as string, selected as string, 0.5) },
  "bg/selected-rest": { from: ["bg/panel", "bg/selected"], to: ([panel, selected]) => mixHex(panel as string, selected as string, 0.5) },
  "bg/hover-menu": { from: ["bg/hover"], to: ([hover]) => hover as string },
  "border/subtle": { from: ["bg/panel", "border/default"], to: ([panel, border]) => mixHex(panel as string, border as string, 0.5) },
  "text/prose": {
    from: ["text/secondary", "text/muted", ...PROSE_BACKGROUNDS],
    to: ([secondary, muted, ...backgrounds]) => proseText(secondary as string, muted as string, backgrounds as string[]),
  },
  "text/faint": { from: ["text/muted", "bg/app"], to: ([muted, app]) => mixHex(muted as string, app as string, 0.25) },
  "text/nav": { from: ["text/muted", "bg/app"], to: ([muted, app]) => navText(muted as string, app as string) },
  "text/link": { from: ["accent", "bg/app", "bg/panel"], to: ([accent, app, panel]) => readableText(hexToLch(accent as string), [app as string, panel as string]) },
  "accent/hover": { from: ["accent"], to: ([accent], kind) => accentHover(hexToLch(accent as string), kind) },
  overlay: { from: [], to: (_, kind) => OVERLAY[kind] },
  ...Object.fromEntries(
    ["syntax/keyword", "syntax/string", "syntax/number", "syntax/function", "syntax/type", "syntax/comment"].map((token) => [
      token,
      {
        from: [...SYNTAX_BACKGROUNDS, "text/muted"],
        to: (sources: string[]) => syntaxColors(sources.slice(0, -1), sources.at(-1) as string)[token] as string,
      },
    ]),
  ),
  ...Object.fromEntries(
    Object.keys(HUE_FAMILIES).map((token) => [
      token,
      { from: [...HUE_BACKGROUNDS], to: (sources: string[]) => hueColors(sources)[token] as string },
    ]),
  ),
} satisfies Partial<Record<ColorToken, Derivation>>;

export const DERIVED_TOKENS = Object.keys(DERIVATIONS) as ColorToken[];

/** Each derived token's sources, in derivation order: a rule may read only tokens derived before it. */
export const DERIVATION_SOURCES: ReadonlyArray<readonly [ColorToken, readonly ColorToken[]]> = (
  Object.entries(DERIVATIONS) as [ColorToken, Derivation][]
).map(([token, rule]) => [token, rule.from]);

interface Upgrade {
  colors: Record<string, string>;
  /** The tokens whose value comes from here, not from the theme. */
  derived: ReadonlySet<ColorToken>;
}

function addMissing(colors: Record<string, string>, kind: Kind): Upgrade {
  const result = { ...colors };
  const derived = new Set<ColorToken>();
  for (const [token, rule] of Object.entries(DERIVATIONS) as [ColorToken, Derivation][]) {
    if (Object.prototype.hasOwnProperty.call(colors, token)) continue;
    // A rule may read a token derived before it (syntax/* reads bg/active).
    const sources = rule.from.map((source) => result[source]);
    if (!sources.every(isValidHex)) continue;
    result[token] = rule.to(sources as string[], kind);
    derived.add(token);
  }
  return { colors: result, derived };
}

/**
 * `colors` with every derivable token it lacks and, for a theme that lacked any, its muted text
 * made readable. A token whose sources are missing or not hex is left out, so validation reports
 * the theme's real problem.
 */
export function deriveMissingTokens(colors: Record<string, string>, kind: Kind): Upgrade {
  const added = addMissing(colors, kind);
  const muted = colors["text/muted"];
  const backgrounds = MUTED_BACKGROUNDS.map((token) => added.colors[token]);
  if (added.derived.size === 0 || !isValidHex(muted) || !backgrounds.every(isValidHex)) return added;
  if (backgrounds.every((bg) => contrast(muted, bg as string) >= 4.5)) return added;
  // text/faint is derived from the muted text, so derive again from the readable one.
  const lifted = addMissing({ ...colors, "text/muted": readableText(hexToLch(muted), backgrounds as string[]) }, kind);
  return { colors: lifted.colors, derived: new Set<ColorToken>([...lifted.derived, "text/muted"]) };
}
