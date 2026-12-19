/** Fractional scroll heights and zoom can leave scrollTop up to a pixel short of its range. */
export const EDGE_TOLERANCE = 1;

/** Whether a wheel of this direction has nowhere left to go in a scroller. */
export function atScrollEdge(
  deltaY: number,
  top: number,
  scrollHeight: number,
  clientHeight: number,
): boolean {
  return deltaY < 0
    ? top <= EDGE_TOLERANCE
    : top >= scrollHeight - clientHeight - EDGE_TOLERANCE;
}
