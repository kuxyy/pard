/**
 * Where the pills of a stacked row sit. Every pill keeps its natural width and the stack only
 * translates them (a compositor-only change), so the offsets come from measured widths.
 */

/** What a stacked pill gives up to the one lying over it, in px. */
export const STACK_OVERLAP = 12;
/** The most of a label pill that shows while stacked, in px: its dot and about three letters, as Linear. */
export const STACK_SLICE = 50;

export interface StackPill {
  /** The pill's natural width. */
  width: number;
  /** A label shows only a slice; the PR badge and the `+N` count show whole (minus the overlap). */
  sliced: boolean;
}

export interface StackLayout {
  /** How far each pill moves right from its spread position to its stacked one. */
  shifts: number[];
  /** The width the stacked pills take, which the row reserves. */
  reserved: number;
  /**
   * How much of each pill's right side is cut off while stacked: all but its slice and the part
   * that lies under the next pill. A label wider than the pill over it would otherwise stick out
   * past that pill's end, into the date.
   */
  clips: number[];
}

/**
 * The spread layout is a plain row with `gap` between the pills, right-anchored; the stacked one
 * lays each pill over the one before, so only `visible` px of it shows. The last pill never moves.
 */
export function stackLayout(pills: readonly StackPill[], gap: number): StackLayout {
  const visible = pills.map((p) =>
    Math.max(0, p.sliced ? Math.min(STACK_SLICE, p.width - STACK_OVERLAP) : p.width - STACK_OVERLAP),
  );
  const shifts = new Array<number>(pills.length).fill(0);
  const clips = pills.map((p, i) => (i === pills.length - 1 ? 0 : Math.max(0, p.width - (visible[i] ?? 0) - STACK_OVERLAP)));
  let reserved = pills[pills.length - 1]?.width ?? 0;
  for (let i = pills.length - 2; i >= 0; i--) {
    const pill = pills[i];
    const next = shifts[i + 1];
    if (pill === undefined || next === undefined) continue;
    shifts[i] = next + pill.width + gap - (visible[i] ?? 0);
    reserved += visible[i] ?? 0;
  }
  return { shifts, reserved, clips };
}
