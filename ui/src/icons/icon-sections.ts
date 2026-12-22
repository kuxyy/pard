// How the picker lays its sections out in rows, and where the arrows land on them.

import { FEATURED_ICONS, type Catalogue } from "./catalogue.ts";
import { ICON_GROUPS } from "./icon-groups.ts";

export interface IconSection {
  readonly label: string;
  readonly icons: readonly string[];
}

/** Suggested and then every group, with only icons of the catalogue; no empty section. */
export function iconSections(catalogue: Catalogue): IconSection[] {
  return [{ label: "Suggested", icons: FEATURED_ICONS }, ...ICON_GROUPS]
    .map(({ label, icons }) => ({ label, icons: icons.filter((name) => name in catalogue) }))
    .filter((section) => section.icons.length > 0);
}

export type PickerRow =
  | { kind: "heading"; label: string }
  | { kind: "icons"; start: number; icons: readonly string[] };

/** The rows the grid draws. `start` is the flat index of the row's first icon; a section always starts a new row. */
export function pickerRows(sections: readonly IconSection[], columns: number): PickerRow[] {
  const rows: PickerRow[] = [];
  let start = 0;
  for (const { label, icons } of sections) {
    rows.push({ kind: "heading", label });
    for (let i = 0; i < icons.length; i += columns) {
      const row = icons.slice(i, i + columns);
      rows.push({ kind: "icons", start, icons: row });
      start += row.length;
    }
  }
  return rows;
}

/** The flat index an arrow lands on. Up and down keep the column across headings and short rows (clamped to the row's last icon); at an end it stays. */
export function stepIcon(rows: readonly PickerRow[], at: number, move: "left" | "right" | "up" | "down"): number {
  const lines = rows.filter((row) => row.kind === "icons");
  const line = lines.findIndex((row) => at >= row.start && at < row.start + row.icons.length);
  const here = lines[line];
  if (here === undefined) return at;
  if (move === "left") return Math.max(at - 1, 0);
  if (move === "right") {
    const last = lines[lines.length - 1] ?? here;
    return Math.min(at + 1, last.start + last.icons.length - 1);
  }
  const next = lines[line + (move === "up" ? -1 : 1)];
  return next === undefined ? at : next.start + Math.min(at - here.start, next.icons.length - 1);
}
