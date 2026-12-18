// Keys the registry names by a symbol that no bundled font holds (the subsets of @fontsource-variable
// have no arrows, return or command sign), so the chip draws the symbol as an icon instead of
// leaving it to a fallback face (docs/design.md › Key, ESLint `pard/no-unbundled-glyph`). `name` is
// what assistive technology reads in its place.

import { KEYLINE, type Drawing } from "../icons/keyline.ts";

export interface KeyGlyph {
  drawing: Drawing;
  name: string;
}

export const KEY_GLYPHS: Readonly<Record<string, KeyGlyph>> = {
  "←": { drawing: KEYLINE.arrowLeft, name: "Left" },
  "→": { drawing: KEYLINE.arrowRight, name: "Right" },
  "↵": { drawing: KEYLINE.cornerDownLeft, name: "Enter" },
  "⌘": { drawing: KEYLINE.command, name: "Command" },
};
