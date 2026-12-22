// Every Keyline icon a pard project or a saved view can wear, by name (docs/design.md › Icons).
// The path data is `keyline-catalogue.json` (scripts/keyline-catalogue.py, @iconify-json/keyline-icons
// 1.2.30, MIT): about a megabyte, so it loads on its own once the app starts (`icon-catalogue.ts`)
// and this file only holds what works on it.

import { ICON_GROUPS } from "./icon-groups.ts";
import type { Drawing } from "./keyline.ts";

/** One icon as the catalogue file keeps it: stroked, filled, filled even-odd, thin strokes. */
export type CatalogueEntry = readonly (readonly string[])[];

export type Catalogue = Readonly<Record<string, CatalogueEntry>>;

/** What a project wears when it has none of its own, or one this build does not know. */
export const PROJECT_DEFAULT_ICON = "box";
/** What a saved view wears when it has none of its own: the sidebar's Views drawing. */
export const VIEW_DEFAULT_ICON = "layers";

/** The names the first twelve project icons were kept under, and the Keyline drawing of each. */
export const LEGACY_ICONS: Readonly<Record<string, string>> = {
  Cube: "box",
  Rocket: "rocket",
  Bolt: "zap",
  Bug: "bug",
  Book: "book-open",
  Globe: "globe",
  Terminal: "terminal",
  Palette: "palette",
  Wrench: "wrench",
  Flask: "flask-conical",
  Star: "star",
  Heart: "heart",
};

/**
 * The icons the picker suggests first, five rows of eight: the ones a developer most likely picks
 * for a project or a view, no two alike. Each is also in its group (`icon-groups.ts`).
 */
export const FEATURED_ICONS: readonly string[] = [
  "box", "rocket", "zap", "bug", "code", "terminal", "git-pull-request", "git-branch",
  "layers", "list", "calendar", "flag", "target", "inbox", "star", "heart",
  "book-open", "file-text", "folder", "message-square", "bell", "users", "user", "shield",
  "lock", "cloud", "database", "server", "cpu", "smartphone", "globe", "puzzle",
  "wrench", "settings", "flask-conical", "palette", "chart-column", "lightbulb", "sparkles", "bookmark",
];

/** The drawing of one catalogue entry. */
export function drawingOf(entry: CatalogueEntry): Drawing {
  const [paths = [], fills = [], evenOdd = [], thin = []] = entry;
  return { paths, fills, evenOdd, thin };
}

/** A stored name as the catalogue spells it: one of the first twelve becomes its Keyline name. */
export function iconName(name: string): string {
  return LEGACY_ICONS[name] ?? name;
}

/** Every name once: the suggested ones, then group by group, then any no group knows, by name. */
export function orderedNames(catalogue: Catalogue): string[] {
  const names = new Set(
    [...FEATURED_ICONS, ...ICON_GROUPS.flatMap((group) => group.icons)].filter((name) => name in catalogue),
  );
  for (const name of Object.keys(catalogue).sort()) names.add(name);
  return [...names];
}

/**
 * The names that match what was typed, best first: the exact name, then names that start with it,
 * then names whose words start with every word typed, then names that only contain it. Words are
 * split on spaces and hyphens, case is ignored. Nothing typed is every name in `ordered`'s order.
 */
export function searchIcons(ordered: readonly string[], query: string): string[] {
  const words = query.toLowerCase().split(/[\s-]+/).filter((w) => w !== "");
  if (words.length === 0) return [...ordered];
  const joined = words.join("-");
  const ranked: [number, number, string][] = [];
  ordered.forEach((name, index) => {
    let rank: number;
    if (name === joined) rank = 0;
    else if (name.startsWith(joined)) rank = 1;
    else {
      const parts = name.split("-");
      if (words.every((w) => parts.some((p) => p.startsWith(w)))) rank = 2;
      else if (name.includes(joined)) rank = 3;
      else return;
    }
    ranked.push([rank, index, name]);
  });
  ranked.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  return ranked.map(([, , name]) => name);
}

/** "git-pull-request" → "Git pull request": how a name is read out and shown in a tooltip. */
export function iconLabel(name: string): string {
  const spaced = name.replace(/-/g, " ");
  return spaced.charAt(0).toUpperCase() + spaced.slice(1);
}
