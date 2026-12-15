import { useRef, type MouseEvent, type ReactNode } from "react";
import { Tooltip, type TooltipLine } from "./Tooltip.tsx";

/** A part with a hint of its own, which wins over the row's; `truncated` only has one while cut. */
function overOwnHint(target: EventTarget): boolean {
  const part = target instanceof Element ? target.closest<HTMLElement>("[data-own-hint]") : null;
  if (part === null) return false;
  if (part.dataset.ownHint !== "truncated") return true;
  return part.scrollWidth > part.clientWidth || part.scrollHeight > part.clientHeight;
}

interface HintHandlers {
  onMouseOver: (e: MouseEvent<HTMLElement>) => void;
  onMouseLeave: () => void;
  /** A click, a context menu or a drag takes the hint away until the pointer comes back. */
  dismiss: () => void;
}

/**
 * The hover hint of a checked row or card: the keys that act on the selection. No
 * `aria-describedby`: it would replace the option's own description while hovered.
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
  // Whether the pointer is on the row itself, so moving between its parts keeps one timer.
  const armed = useRef(false);
  return (
    <Tooltip lines={checked ? lines : []}>
      {(trigger) =>
        children({
          onMouseOver: (e) => {
            const want = checked && !overOwnHint(e.target);
            if (want === armed.current) return;
            armed.current = want;
            if (want) trigger.onMouseEnter(e);
            else trigger.onMouseLeave();
          },
          onMouseLeave: () => {
            armed.current = false;
            trigger.onMouseLeave();
          },
          dismiss: trigger.onClickCapture,
        })
      }
    </Tooltip>
  );
}
