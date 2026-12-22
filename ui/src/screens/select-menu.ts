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

export interface PlaceAnchor {
  left: number;
  top: number;
  bottom: number;
  right?: number;
}

/**
 * The one placement rule of what a button opens. The box's left edge is on the anchor's left
 * (`start`) or its right edge on the anchor's right (`end`), 4 px under it, above it when it would
 * pass the window's bottom margin and there is more room there, and inside the window's margins.
 * `origin` is the `transform-origin` it grows from: the anchor's middle, on the edge facing it.
 */
export function placeBox(
  anchor: PlaceAnchor,
  size: { width: number; height: number },
  view: { width: number; height: number },
  align: "start" | "end" = "start",
): { top: number; left: number; origin: string } {
  const below = anchor.bottom + GAP;
  const roomBelow = view.height - MARGIN - below;
  const above = size.height > roomBelow && anchor.top - GAP - MARGIN > roomBelow;
  const top = Math.max(MARGIN, above ? anchor.top - GAP - size.height : Math.min(below, view.height - MARGIN - size.height));
  const right = anchor.right ?? anchor.left;
  const wanted = align === "end" ? right - size.width : anchor.left;
  const left = Math.max(MARGIN, Math.min(wanted, view.width - size.width - MARGIN));
  const x = Math.max(0, Math.min(size.width, Math.round((anchor.left + right) / 2 - left)));
  return { top, left, origin: `${x}px ${above ? "bottom" : "top"}` };
}
