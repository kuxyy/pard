// Every Keyline icon a pard project or a saved view can wear, by name (docs/design.md › Icons).
// The path data is `keyline-catalogue.json` (scripts/keyline-catalogue.py, @iconify-json/keyline-icons
// 1.2.30, MIT): about a megabyte, so it loads on its own once the app starts (`icon-catalogue.ts`)
// and this file only holds what works on it.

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
 * The icons the picker shows first, before the whole catalogue in name order: the twelve of the
 * first projects, then the ones a project or a view is most often about.
 */
export const FEATURED_ICONS: readonly string[] = [
  "box", "rocket", "zap", "bug", "book-open", "globe", "terminal", "palette",
  "wrench", "flask-conical", "star", "heart", "layers", "list", "calendar", "flag",
  "target", "inbox", "circle-dot", "git-branch", "git-pull-request", "code", "shield", "lock",
  "users", "user", "cloud", "database", "server", "cpu", "smartphone", "monitor",
  "puzzle", "compass", "map", "bookmark", "tag", "trophy", "sparkles", "flame",
  "leaf", "sun", "moon", "coffee", "camera", "gamepad", "bell", "megaphone",
  "briefcase", "package", "truck", "shopping-cart", "wallet", "chart-bar", "chart-line", "activity",
  "lightbulb", "brain", "atom", "anchor", "feather", "grid-2x2", "folder", "file-text",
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

/** Every name, the featured ones first, then the rest in name order. */
export function orderedNames(catalogue: Catalogue): string[] {
  const featured = FEATURED_ICONS.filter((name) => name in catalogue);
  const shown = new Set(featured);
  return [...featured, ...Object.keys(catalogue).filter((name) => !shown.has(name)).sort()];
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
