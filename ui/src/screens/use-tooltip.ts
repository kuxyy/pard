// When a tooltip shows (Tooltip.tsx draws it): after `--delay-tooltip` of hover (at once for a
// neighbour of one just shown, see tooltip-streak.ts), at once on keyboard focus, and away on
// blur, mouse leave, a click or Esc.

import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type FocusEvent, type MouseEvent } from "react";
import { pressed } from "../shortcuts/registry.ts";
import { parseDuration, tooltipStreak } from "./tooltip-streak.ts";

/** The one source of the tooltip's times is their token in src/themes/scale.css. */
export function time(
  token: "--delay-tooltip" | "--delay-tooltip-streak" | "--delay-tooltip-rest" | "--delay-submenu-aim",
): number {
  return parseDuration(getComputedStyle(document.documentElement).getPropertyValue(token));
}

/** True when the element's text does not fit and is cut off. */
function isCutOff(element: HTMLElement): boolean {
  return element.scrollWidth > element.clientWidth || element.scrollHeight > element.clientHeight;
}

export function useTooltip({ truncated = false }: { truncated?: boolean } = {}) {
  const id = useId();
  // The control the tooltip hangs from, while it shows.
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  // Shown by a hover streak: it comes without the enter motion.
  const [instant, setInstant] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const hide = useCallback(() => {
    clearTimeout(timer.current);
    setAnchor(null);
  }, []);
  useEffect(() => () => clearTimeout(timer.current), []);
  const show = (element: HTMLElement, atOnce = false) => {
    if (truncated && !isCutOff(element)) return;
    setInstant(atOnce);
    setAnchor(element);
  };
  const dismiss = () => {
    tooltipStreak.end();
    hide();
  };

  // Esc only takes the tooltip away: what the screen does with Esc stays.
  useLayoutEffect(() => {
    if (anchor === null) return;
    const onKey = (e: KeyboardEvent) => {
      if (!pressed(e, "dialog.cancel")) return;
      tooltipStreak.end();
      hide();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [anchor, hide]);

  const trigger = {
    "aria-describedby": anchor === null ? undefined : id,
    onMouseEnter: (e: MouseEvent<HTMLElement>) => {
      const element = e.currentTarget;
      clearTimeout(timer.current);
      const delay = tooltipStreak.delay(performance.now(), time("--delay-tooltip"), time("--delay-tooltip-streak"));
      if (delay === 0) show(element, true);
      else timer.current = setTimeout(() => show(element), delay);
    },
    onMouseLeave: () => {
      if (anchor !== null) tooltipStreak.left(performance.now());
      hide();
    },
    onFocus: (e: FocusEvent<HTMLElement>) => {
      if (e.currentTarget.matches(":focus-visible")) show(e.currentTarget);
    },
    onBlur: hide,
    // In the capture phase, so the element's own `onClick` is free.
    onClickCapture: dismiss,
  };
  return { id, anchor, instant, trigger, hide };
}
