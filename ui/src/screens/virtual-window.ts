// A small windowing for long lists of rows with known heights: only the rows in view (plus a few
// on each side) are in the DOM. Pure, so the scroll math is tested without a browser.

/** Each row's top, plus the total height at the end: `offsets[i]` is where row `i` starts. */
export function rowOffsets(heights: readonly number[]): number[] {
  const offsets = new Array<number>(heights.length + 1);
  offsets[0] = 0;
  for (let i = 0; i < heights.length; i++) offsets[i + 1] = (offsets[i] ?? 0) + (heights[i] ?? 0);
  return offsets;
}

/** The first row whose bottom is below `y`. */
function rowAt(offsets: readonly number[], y: number): number {
  let lo = 0;
  let hi = offsets.length - 2;
  if (hi < 0) return 0;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if ((offsets[mid + 1] ?? 0) <= y) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/** The rows `[start, end)` to render for a viewport at `scrollTop`, with `overscan` rows around. */
export function visibleRange(
  offsets: readonly number[],
  scrollTop: number,
  viewport: number,
  overscan: number,
): { start: number; end: number } {
  const count = offsets.length - 1;
  if (count <= 0) return { start: 0, end: 0 };
  const first = rowAt(offsets, Math.max(scrollTop, 0));
  const last = rowAt(offsets, Math.max(scrollTop + viewport - 1, 0));
  return { start: Math.max(first - overscan, 0), end: Math.min(last + 1 + overscan, count) };
}

/**
 * The `scrollTop` that shows rows `[from, to]` whole, moving as little as possible; the current
 * one when they already are. `from` may be a header above the focused row, to keep it in view.
 */
export function revealScroll(
  offsets: readonly number[],
  from: number,
  to: number,
  scrollTop: number,
  viewport: number,
): number {
  const top = offsets[from] ?? 0;
  const bottom = offsets[to + 1] ?? top;
  if (top < scrollTop) return top;
  if (bottom > scrollTop + viewport) return Math.max(bottom - viewport, 0);
  return scrollTop;
}
