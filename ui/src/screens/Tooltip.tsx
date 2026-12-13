import "./Tooltip.css";
import { useLayoutEffect, useRef, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { useTooltip } from "./use-tooltip.ts";

/** Where the surface goes: beside a sidebar item, above a footer icon. */
export type Side = "right" | "top";

/** The room kept between the surface and the window's edge. */
const EDGE = 4;

/** A surface drawn over the page next to `anchor`, kept inside the window. */
export function Floating({
  anchor,
  side,
  children,
  ...props
}: {
  anchor: HTMLElement;
  side: Side;
  id: string;
  className: "tooltip" | "popover";
  role: "tooltip" | "dialog";
  "aria-label"?: string;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  // After every render: its size follows its content.
  useLayoutEffect(() => {
    const element = ref.current;
    if (element === null) return;
    const from = anchor.getBoundingClientRect();
    const { offsetWidth: width, offsetHeight: height } = element;
    const left = side === "right" ? from.right + 8 : from.left;
    const top = side === "right" ? from.top + (from.height - height) / 2 : from.top - height - 8;
    element.style.left = `${Math.max(EDGE, Math.min(left, window.innerWidth - width - EDGE))}px`;
    element.style.top = `${Math.max(EDGE, Math.min(top, window.innerHeight - height - EDGE))}px`;
  });
  return createPortal(
    <div ref={ref} {...props}>
      {children}
    </div>,
    document.body,
  );
}

/** One line of a tooltip: what the control does, then the keys that do it. */
export interface TooltipLine {
  label: string;
  keys?: readonly string[];
}

/**
 * The tooltip of one control: its name and shortcut, so no key chip sits inside the button. The
 * child gets the props to spread on the control.
 */
export function Tooltip({
  lines,
  side = "right",
  children,
}: {
  lines: readonly TooltipLine[];
  side?: Side;
  children: (trigger: ReturnType<typeof useTooltip>["trigger"]) => ReactNode;
}) {
  const { id, anchor, trigger } = useTooltip();
  return (
    <>
      {children(trigger)}
      {anchor !== null && (
        <Floating anchor={anchor} side={side} id={id} className="tooltip" role="tooltip">
          {lines.map((line) => (
            <span key={line.label} className="tooltip-line">
              <span>{line.label}</span>
              {line.keys?.map((key, i) => (
                <kbd key={`${key}-${i}`} className="key">
                  {key}
                </kbd>
              ))}
            </span>
          ))}
        </Floating>
      )}
    </>
  );
}
