// What the issue list's filter menu shows: one chip per filter that is on, and how many are on.
// The title text is not one of them: it has its own field beside the menu.

import { NO_MILESTONE, NO_PRIORITY, type Filters } from "./issue-list.ts";

/** The filters the menu holds, in the order it shows them. */
export const FILTER_FIELDS = ["status", "label", "priority", "milestone", "repo"] as const;

export type FilterField = (typeof FILTER_FIELDS)[number];

export interface FilterChip {
  field: FilterField;
  /** What the chip says: "Label: bug", "No priority". */
  text: string;
}

/** The menu's name for a field, also the end of its select's accessible name ("Filter by label"). */
export function fieldName(field: FilterField): string {
  return field === "repo" ? "repository" : field;
}

/** One chip per filter that is on, in the menu's order. */
export function filterChips(filters: Filters): FilterChip[] {
  const chips: FilterChip[] = [];
  for (const field of FILTER_FIELDS) {
    const value = filters[field] ?? null;
    if (value === null) continue;
    if (field === "priority" && value === NO_PRIORITY) chips.push({ field, text: "No priority" });
    else if (field === "milestone" && value === NO_MILESTONE) chips.push({ field, text: "No milestone" });
    else chips.push({ field, text: `${field === "repo" ? "Repository" : capital(field)}: ${value}` });
  }
  return chips;
}

/** How many of the menu's filters are on (the title text is not counted). */
export function activeFilterCount(filters: Filters): number {
  return filterChips(filters).length;
}

/** Every filter of the menu off; the title text stays. */
export const NO_MENU_FILTERS: Pick<Filters, FilterField> = {
  status: null,
  label: null,
  priority: null,
  milestone: null,
  repo: null,
};

function capital(word: string): string {
  return word.charAt(0).toUpperCase() + word.slice(1);
}
