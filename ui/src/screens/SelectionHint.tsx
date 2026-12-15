import { useEffect, useId, useRef, useState, type MouseEvent, type ReactNode } from "react";
import { Floating, type Anchor, type TooltipLine } from "./Tooltip.tsx";
import { time } from "./use-tooltip.ts";
import { KeyChips } from "../shortcuts/KeyChips.tsx";

/** How far the pointer may drift and still count as resting, in px. */
const STILL = 4;

/** A part with a hint of its own, which wins over the row's; `truncated` only has one while cut. */
function overOwnHint(target: EventTarget): boolean {
  const part = target instanceof Element ? target.closest<HTMLElement>("[data-own-hint]") : null;
  if (part === null) return false;
  if (part.dataset.ownHint !== "truncated") return true;
  return part.scrollWidth > part.clientWidth || part.scrollHeight > part.clientHeight;
}

/** Spread on the row or card. */
interface HintHandlers {
  onMouseEnter: () => void;
  onMouseMove: (e: MouseEvent<HTMLElement>) => void;
  onMouseLeave: () => void;
  onMouseDownCapture: () => void;
  onClickCapture: () => void;
  onContextMenuCapture: () => void;
  onDragStartCapture: () => void;
}

/** When the hint shows: the spot it hangs from while the pointer rests there, and the handlers. */
function useRestingHint(checked: boolean) {
  // Where it shows: the spot the pointer rested on. `last` is where it hangs while it leaves.
  const [shown, setShown] = useState<Anchor | null>(null);
  const [last, setLast] = useState<Anchor | null>(null);
  if (shown !== null && shown !== last) setLast(shown);
  // The resting spot being waited on or shown, and how to stop waiting and hide.
  const rest = useRef<{ x: number; y: number; stop: () => void } | null>(null);
  const blocked = useRef(false);

  const close = () => {
    rest.current?.stop();
    rest.current = null;
    setShown(null);
  };
  const dismiss = () => {
    blocked.current = true;
    close();
  };
  const leave = () => {
    blocked.current = false;
    close();
  };
  const wait = (x: number, y: number) => {
    close();
    const timer = setTimeout(
      () => setShown({ getBoundingClientRect: () => new DOMRect(x, y) }),
      time("--delay-tooltip-rest"),
    );
    window.addEventListener("keydown", dismiss, true);
    window.addEventListener("scroll", close, true);
    rest.current = {
      x,
      y,
      stop: () => {
        clearTimeout(timer);
        window.removeEventListener("keydown", dismiss, true);
        window.removeEventListener("scroll", close, true);
      },
    };
  };
  useEffect(() => () => rest.current?.stop(), []);

  const handlers: HintHandlers = {
    // Entering means it had left, however the block was set.
    onMouseEnter: leave,
    onMouseMove: (e) => {
      if (!checked || blocked.current || e.buttons !== 0 || overOwnHint(e.target)) {
        close();
        return;
      }
      const from = rest.current;
      if (from === null || Math.hypot(e.clientX - from.x, e.clientY - from.y) > STILL) {
        wait(e.clientX, e.clientY);
      }
    },
    onMouseLeave: leave,
    onMouseDownCapture: dismiss,
    onClickCapture: dismiss,
    onContextMenuCapture: dismiss,
    onDragStartCapture: dismiss,
  };
  return { anchor: shown ?? last, open: checked && shown !== null, handlers };
}

/**
 * The hover hint of a checked row or card: the keys that act on the selection. It is quieter than
 * a <Tooltip>: it opens at the pointer once that rests for `--delay-tooltip-rest`, never on focus
 * and never at once after a neighbour. Moving or scrolling takes it away; a key, a click, a drag
 * or the context menu keeps it away until the pointer leaves the row. No `aria-describedby`: it
 * would replace the option's own description while hovered.
 */
export function SelectionHint({
  lines,
  checked,
  children,
}: {
  lines: readonly TooltipLine[];
  checked: boolean;
  children: (hint: HintHandlers) => ReactNode;
}) {
  const id = useId();
  const { anchor, open, handlers } = useRestingHint(checked);
  return (
    <>
      {children(handlers)}
      {anchor !== null && lines.length > 0 && (
        <Floating
          anchor={anchor}
          side="pointer"
          id={id}
          className="tooltip"
          role="tooltip"
          open={open}
          quiet
        >
          {lines.map((line) => (
            <span key={line.label} className="tooltip-line">
              <span className="tooltip-label">{line.label}</span>
              {line.keys !== undefined && <KeyChips keys={line.keys} />}
            </span>
          ))}
        </Floating>
      )}
    </>
  );
}
