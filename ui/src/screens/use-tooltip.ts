// When a tooltip shows (Tooltip.tsx draws it): after 500 ms of hover, at once on keyboard focus,
// and away on blur, mouse leave, a click or Esc.

import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type FocusEvent, type MouseEvent } from "react";

export const TOOLTIP_DELAY_MS = 500;

export function useTooltip() {
  const id = useId();
  // The control the tooltip hangs from, while it shows.
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const hide = useCallback(() => {
    clearTimeout(timer.current);
    setAnchor(null);
  }, []);
  useEffect(() => () => clearTimeout(timer.current), []);

  // Esc only takes the tooltip away: what the screen does with Esc stays.
  useLayoutEffect(() => {
    if (anchor === null) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") hide();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [anchor, hide]);

  const trigger = {
    "aria-describedby": anchor === null ? undefined : id,
    onMouseEnter: (e: MouseEvent<HTMLElement>) => {
      const element = e.currentTarget;
      clearTimeout(timer.current);
      timer.current = setTimeout(() => setAnchor(element), TOOLTIP_DELAY_MS);
    },
    onMouseLeave: hide,
    onFocus: (e: FocusEvent<HTMLElement>) => {
      if (e.currentTarget.matches(":focus-visible")) setAnchor(e.currentTarget);
    },
    onBlur: hide,
    onClick: hide,
  };
  return { id, anchor, trigger, hide };
}
