// The pure part of <Select> (Select.tsx): its options, what the trigger reads, how the arrows
// move and where the menu goes.

export interface SelectOption {
  value: string;
  label: string;
}

/** Options under a heading, as `<optgroup>` had them. */
export interface SelectGroup {
  label: string;
  options: readonly SelectOption[];
}

export type SelectItem = SelectOption | SelectGroup;

export function isGroup(item: SelectItem): item is SelectGroup {
  return "options" in item;
}

/** Every option in the order the menu shows it: what the arrows walk. */
export function flattenOptions(items: readonly SelectItem[]): SelectOption[] {
  return items.flatMap((item) => (isGroup(item) ? item.options : [item]));
}

/** What the trigger reads: the chosen option's label, else the value itself, never another option. */
export function shownLabel(options: readonly SelectOption[], value: string): string {
  return options.find((o) => o.value === value)?.label ?? (value || "—");
}

/** The active option after one arrow press, wrapping at both ends. */
export function stepActive(active: number, step: 1 | -1, count: number): number {
  return count === 0 ? 0 : (active + step + count) % count;
}

const GAP = 4;
const MARGIN = 8;

/**
 * The top-left corner of a floating box: 4 px under the anchor, above it when it would leave the
 * window, and inside the window's edges either way.
 */
export function placeBox(
  anchor: { left: number; top: number; bottom: number },
  size: { width: number; height: number },
  view: { width: number; height: number },
): { top: number; left: number } {
  const below = anchor.bottom + GAP;
  const top = below + size.height <= view.height - MARGIN ? below : Math.max(MARGIN, anchor.top - GAP - size.height);
  const left = Math.max(MARGIN, Math.min(anchor.left, view.width - size.width - MARGIN));
  return { top, left };
}
