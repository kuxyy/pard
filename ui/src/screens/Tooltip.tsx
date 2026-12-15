import "./Tooltip.css";
import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { usePresence } from "./use-presence.ts";
import { useTooltip } from "./use-tooltip.ts";
import { KeyChips } from "../shortcuts/KeyChips.tsx";

/**
 * Where the surface goes: beside a sidebar item, above (below when there is no room), or below and
 * right of the pointer (on the other side of it near an edge).
 */
export type Side = "right" | "top" | "pointer";

/** What the surface hangs from: an element, or the spot the pointer rests on. */
export type Anchor = Pick<Element, "getBoundingClientRect">;

/** How far from the pointer its near corner is: clear of the text the pointer is on. */
const POINTER = { x: 12, y: 16 };

/** The room kept between the surface and the window's edge. */
const EDGE = 4;

/** A surface drawn over the page next to `anchor`, kept inside the window. */
export function Floating({
  anchor,
  side,
  children,
  className,
  open = true,
  instant = false,
  quiet = false,
  ...props
}: {
  /** False while it leaves: it stays, with its exit motion, then renders nothing. */
  open?: boolean;
  /** Shown without the enter motion. */
  instant?: boolean;
  /** Lighter labels, for a hint nobody asked for. */
  quiet?: boolean;
  anchor: Anchor;
  side: Side;
  id: string;
  className: "tooltip" | "popover";
  role: "tooltip" | "dialog";
  "aria-label"?: string;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const present = usePresence(open, ref);
  // After every render: its size follows its content.
  useLayoutEffect(() => {
    const element = ref.current;
    // A leaving one stays where it is: its anchor may be gone.
    if (element === null || !open) return;
    const from = anchor.getBoundingClientRect();
    const { offsetWidth: width, offsetHeight: height } = element;
    const place = (left: number, top: number) => {
      element.style.left = `${Math.max(EDGE, Math.min(left, window.innerWidth - width - EDGE))}px`;
      element.style.top = `${Math.max(EDGE, Math.min(top, window.innerHeight - height - EDGE))}px`;
    };
    if (side === "pointer") {
      const flipX = from.left + POINTER.x + width > window.innerWidth - EDGE;
      const flipY = from.top + POINTER.y + height > window.innerHeight - EDGE;
      place(
        flipX ? from.left - POINTER.x - width : from.left + POINTER.x,
        flipY ? from.top - POINTER.y - height : from.top + POINTER.y,
      );
      element.style.setProperty("--surface-origin", `${flipX ? "right" : "left"} ${flipY ? "bottom" : "top"}`);
      return;
    }
    const left = side === "right" ? from.right + 8 : from.left;
    const above = from.top - height - 8;
    const top =
      side === "right" ? from.top + (from.height - height) / 2 : above < EDGE ? from.bottom + 8 : above;
    place(left, top);
    // It grows from the edge that faces the anchor.
    const origin = side === "right" ? "left center" : above < EDGE ? "center top" : "center bottom";
    element.style.setProperty("--surface-origin", origin);
  });
  if (!present) return null;
  return createPortal(
    <div
      ref={ref}
      {...props}
      className={`${className} surface`}
      data-state={open ? "open" : "closed"}
      data-instant={instant || undefined}
      data-quiet={quiet || undefined}
      aria-hidden={!open || undefined}
    >
      {children}
    </div>,
    document.body,
  );
}

/** One line of a tooltip: what the control does, then the keys that do it. */
export interface TooltipLine {
  label: string;
  keys?: readonly string[] | undefined;
}

/**
 * Every hover hint of the app (the native `title` is banned by ESLint `pard/no-native-title`): a
 * control's name and shortcut, so no key chip sits inside the button, or the text behind a
 * shortened or symbolic value. Give it `label` (and `keys`), or several `lines`; with neither,
 * nothing shows. `truncated` shows it only while the text of the element is cut off. The child
 * gets the props to spread on the element; its own `onClick` stays.
 */
export function Tooltip({
  label,
  keys,
  lines = label ? [{ label, keys }] : [],
  side = "top",
  truncated = false,
  children,
}: {
  label?: string | undefined;
  keys?: readonly string[] | undefined;
  lines?: readonly TooltipLine[];
  side?: Side;
  truncated?: boolean;
  children: (trigger: ReturnType<typeof useTooltip>["trigger"]) => ReactNode;
}) {
  const { id, anchor, instant, trigger } = useTooltip({ truncated });
  const shown = lines.length > 0 ? anchor : null;
  // Where it hangs while it leaves.
  const [last, setLast] = useState<HTMLElement | null>(null);
  if (shown !== null && shown !== last) setLast(shown);
  const from = shown ?? last;
  return (
    <>
      {children(shown === null ? { ...trigger, "aria-describedby": undefined } : trigger)}
      {from !== null && lines.length > 0 && (
        <Floating
          anchor={from}
          side={side}
          id={id}
          className="tooltip"
          role="tooltip"
          open={shown !== null}
          instant={instant}
        >
          {lines.map((line) => (
            <span key={line.label} className="tooltip-line">
              <span>{line.label}</span>
              {line.keys !== undefined && <KeyChips keys={line.keys} />}
            </span>
          ))}
        </Floating>
      )}
    </>
  );
}
