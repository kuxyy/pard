// Keeps a floating surface in the DOM while its exit transition runs (base.css › Surfaces and
// motion). The wait is the transitions themselves, so no duration is repeated here, and with no
// transition (reduced motion) the surface goes at once.

import { useLayoutEffect, useState, type RefObject } from "react";

/**
 * Whether to render the surface: while `open`, and after that until the transitions of
 * `surface` end. The caller sets `data-state` to `open` or `closed` on it.
 */
export function usePresence(open: boolean, surface: RefObject<HTMLElement | null>): boolean {
  const [present, setPresent] = useState(open);
  if (open && !present) setPresent(true);
  useLayoutEffect(() => {
    if (open || !present) return;
    let reopened = false;
    // Reading them flushes the styles, so the transitions `data-state="closed"` starts are listed.
    const exits = surface.current?.getAnimations() ?? [];
    void Promise.allSettled(exits.map((exit) => exit.finished)).then(() => {
      if (!reopened) setPresent(false);
    });
    return () => {
      reopened = true;
    };
  }, [open, present, surface]);
  return open || present;
}
