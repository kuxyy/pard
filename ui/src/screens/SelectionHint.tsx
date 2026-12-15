import "./ContextMenu.css";
import { useEffect, useLayoutEffect, useRef, useState, type MouseEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { time } from "./use-tooltip.ts";
import { usePresence } from "./use-presence.ts";
import { placeAt } from "./context-menu.ts";
import type { Anchor } from "./FieldMenu.tsx";
import { ChevronIcon } from "../icons/GitHubIcons.tsx";
import { KeyChips } from "../shortcuts/KeyChips.tsx";
import { ariaKeys, chips, isModifier, pressed, type ShortcutId } from "../shortcuts/registry.ts";
import { isTyping } from "../shortcuts/go.ts";

/** How far the pointer may drift and still count as resting, in px. */
const STILL = 4;
/** How far from the pointer the hint's near corner is: clear of the text the pointer is on. */
const POINTER = { x: 12, y: 16 };

interface Point {
  x: number;
  y: number;
}

/** A line's menu, drawn beside it: `onClose` leaves it for the hint, `onDone` closes both. */
export type Submenu = (props: { anchor: Anchor; onClose: () => void; onDone: () => void }) => ReactNode;

export interface SelectionLine {
  label: string;
  shortcut: ShortcutId;
  /** Acts on the selection at once; for a line with a menu, says why there is none. */
  run: (row: Element) => void;
  /** The line's menu, or `null` when it cannot open one. */
  menu?: (row: Element) => Submenu | null;
}

/** The open hint's claim on the pointer: no other row waits for a hint while it is inside. */
let holding: ((at: Point) => boolean) | null = null;

function hold(claim: (at: Point) => boolean) {
  holding = claim;
}

function release(claim: ((at: Point) => boolean) | null) {
  if (holding === claim) holding = null;
}

function held(at: Point): boolean {
  return holding?.(at) === true;
}

/** A part with a hint of its own, which wins over the row's; `truncated` only has one while cut. */
function overOwnHint(target: EventTarget): boolean {
  const part = target instanceof Element ? target.closest<HTMLElement>("[data-own-hint]") : null;
  if (part === null) return false;
  if (part.dataset.ownHint !== "truncated") return true;
  return part.scrollWidth > part.clientWidth || part.scrollHeight > part.clientHeight;
}

/** The box as laid out: a surface still growing in would measure smaller. */
function laidOut(element: HTMLElement) {
  const { offsetLeft: left, offsetTop: top, offsetWidth: width, offsetHeight: height } = element;
  return { left, top, right: left + width, bottom: top + height };
}

function within(at: Point, box: ReturnType<typeof laidOut>): boolean {
  return at.x >= box.left && at.x <= box.right && at.y >= box.top && at.y <= box.bottom;
}

function inTriangle(p: Point, a: Point, b: Point, c: Point): boolean {
  const side = (u: Point, v: Point) => (p.x - v.x) * (u.y - v.y) - (u.x - v.x) * (p.y - v.y);
  const sides = [side(a, b), side(b, c), side(c, a)];
  return !(sides.some((s) => s < 0) && sides.some((s) => s > 0));
}

/** The way from the spot the pointer rested on to the hint: the hull of that spot and the box. */
function onTheWay(at: Point, spot: Point, box: ReturnType<typeof laidOut>): boolean {
  const corners = [
    { x: box.left, y: box.top },
    { x: box.right, y: box.top },
    { x: box.right, y: box.bottom },
    { x: box.left, y: box.bottom },
  ];
  return corners.some((corner, i) => inTriangle(at, spot, corner, corners[(i + 1) % 4] as Point));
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

/** When the menu of `lines` shows, what goes on the row or card, and the menu itself. */
function useHintMenu(lines: readonly SelectionLine[], checked: boolean) {
  // Where it shows: the spot the pointer rested on, and the row under it.
  const [shown, setShown] = useState<{ spot: Point; row: Element } | null>(null);
  const [sub, setSub] = useState<{ index: number; anchor: Anchor; menu: Submenu } | null>(null);
  // The resting spot being waited on or shown, and how to stop waiting.
  const rest = useRef<(Point & { open: boolean; stop: () => void }) | null>(null);
  const blocked = useRef(false);
  const wrap = useRef<HTMLDivElement>(null);
  const surface = useRef<HTMLDivElement>(null);
  const claim = useRef<((at: Point) => boolean) | null>(null);
  // The pointer's last step, while open.
  const step = useRef<{ from: Point | null; to: Point | null }>({ from: null, to: null });
  // The line waited on while the pointer crosses it towards another line's menu.
  const aim = useRef<ReturnType<typeof setTimeout>>(undefined);
  // What had the focus before a line's menu took it.
  const returnTo = useRef<HTMLElement | null>(null);
  const open = checked && shown !== null;
  const present = usePresence(open, surface);
  // Where it hangs while it leaves.
  const [last, setLast] = useState(shown);
  if (shown !== null && shown !== last) setLast(shown);
  const at = shown ?? last;

  const restoreFocus = () => {
    if (wrap.current?.contains(document.activeElement)) returnTo.current?.focus();
  };
  const close = () => {
    rest.current?.stop();
    rest.current = null;
    clearTimeout(aim.current);
    release(claim.current);
    restoreFocus();
    setSub(null);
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
  const closeSub = () => {
    restoreFocus();
    setSub(null);
  };

  const wait = (x: number, y: number, row: Element) => {
    close();
    const onKey = () => dismiss();
    const onScroll = () => close();
    const timer = setTimeout(() => {
      const waiting = rest.current;
      if (waiting === null) return;
      waiting.stop();
      waiting.open = true;
      claim.current = (point) => {
        const hint = surface.current;
        if (hint === null) return false;
        const menu = wrap.current?.querySelector<HTMLElement>(".field-menu");
        const box = laidOut(hint);
        return (
          Math.hypot(point.x - x, point.y - y) <= STILL ||
          within(point, box) ||
          (menu != null && within(point, laidOut(menu))) ||
          onTheWay(point, { x, y }, box)
        );
      };
      hold(claim.current);
      setShown({ spot: { x, y }, row });
    }, time("--delay-tooltip-rest"));
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("scroll", onScroll, true);
    rest.current = {
      x,
      y,
      open: false,
      stop: () => {
        clearTimeout(timer);
        window.removeEventListener("keydown", onKey, true);
        window.removeEventListener("scroll", onScroll, true);
      },
    };
  };
  useEffect(
    () => () => {
      rest.current?.stop();
      clearTimeout(aim.current);
      release(claim.current);
    },
    [],
  );

  const line = (index: number) => surface.current?.children[index];

  /** Opens the menu of the line `index` beside it, or closes the one open if it has none. */
  const openSub = (index: number): boolean => {
    if (sub?.index === index) return true;
    const hint = surface.current;
    const item = line(index);
    const menu = shown === null ? null : (lines[index]?.menu?.(shown.row) ?? null);
    if (hint === null || !(item instanceof HTMLElement) || menu === null) {
      closeSub();
      return false;
    }
    if (!wrap.current?.contains(document.activeElement)) {
      returnTo.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    }
    const box = laidOut(hint);
    const top = box.top + hint.clientTop + item.offsetTop;
    setSub({
      index,
      menu,
      anchor: { left: box.left, top, bottom: top + item.offsetHeight, beside: box },
    });
    return true;
  };

  /**
   * Whether the last step went towards the open menu. The way to an option below runs over the
   * next lines, which must not take the menu away.
   */
  const headingToMenu = () => {
    const hint = surface.current;
    const menu = wrap.current?.querySelector<HTMLElement>(".field-menu");
    const { from, to } = step.current;
    if (hint === null || menu == null || from === null || to === null) return false;
    const box = laidOut(menu);
    const near = box.left >= laidOut(hint).right - 1 ? box.left : box.right;
    return (
      Math.abs(near - to.x) < Math.abs(near - from.x) &&
      inTriangle(to, from, { x: near, y: box.top }, { x: near, y: box.bottom })
    );
  };

  /** The pointer is over the line `index`; on the way to a menu, it must stop there first. */
  const point = (index: number) => {
    clearTimeout(aim.current);
    if (!headingToMenu()) openSub(index);
    else aim.current = setTimeout(() => openSub(index), time("--delay-submenu-aim"));
  };

  /** A click or the line's key: its menu, or its action at once. */
  const choose = (index: number) => {
    const chosen = lines[index];
    clearTimeout(aim.current);
    if (chosen === undefined || shown === null || openSub(index)) return;
    dismiss();
    chosen.run(shown.row);
  };

  // While it is open: the pointer, the keys and the scroll of the whole window.
  useLayoutEffect(() => {
    if (!open) return;
    const inside = (target: EventTarget | null) => target instanceof Node && wrap.current?.contains(target) === true;
    const onMove = (e: globalThis.MouseEvent) => {
      const to = { x: e.clientX, y: e.clientY };
      step.current = { from: step.current.to, to };
      if (claim.current?.(to) !== true) close();
    };
    // Out of the window: no more moves will say so.
    const onOut = (e: globalThis.MouseEvent) => {
      if (e.relatedTarget === null) close();
    };
    const onDown = (e: globalThis.MouseEvent) => {
      if (!inside(e.target)) dismiss();
    };
    const onScroll = (e: Event) => {
      if (!inside(e.target)) close();
    };
    const onKey = (e: KeyboardEvent) => {
      // A line's menu has its own keys, and a modifier alone is not a key yet.
      if (inside(e.target) || isModifier(e)) return;
      const target = e.target instanceof Element ? e.target : null;
      // Keys that belong to a field, a menu or a dialog stay theirs.
      const theirs = isTyping(e.target) || target?.closest('[role="menu"], [role="dialog"]') != null;
      const index = theirs ? -1 : lines.findIndex((entry) => pressed(e, entry.shortcut));
      const esc = !theirs && pressed(e, "list.clearSelection");
      if (index < 0 && !esc) {
        dismiss();
        return;
      }
      e.preventDefault();
      e.stopImmediatePropagation();
      if (esc) dismiss();
      else choose(index);
    };
    window.addEventListener("mousemove", onMove, true);
    window.addEventListener("mouseout", onOut, true);
    window.addEventListener("mousedown", onDown, true);
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("mousemove", onMove, true);
      window.removeEventListener("mouseout", onOut, true);
      window.removeEventListener("mousedown", onDown, true);
      window.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("keydown", onKey, true);
    };
  });

  // After every render: its size follows its lines. A leaving one stays where it is.
  useLayoutEffect(() => {
    const hint = surface.current;
    if (hint === null || !open) return;
    const { x, y } = shown.spot;
    const place = placeAt(
      { x: x + POINTER.x, y: y + POINTER.y },
      { width: hint.offsetWidth, height: hint.offsetHeight },
      { width: window.innerWidth, height: window.innerHeight },
      x - POINTER.x,
      y - POINTER.y,
    );
    hint.style.left = `${place.left}px`;
    hint.style.top = `${place.top}px`;
    hint.style.setProperty("--surface-origin", place.origin);
  });

  const handlers: HintHandlers = {
    // Entering means it had left, however the block was set. An open one may be on its way.
    onMouseEnter: () => {
      if (rest.current?.open !== true) leave();
    },
    onMouseMove: (e) => {
      // Open: the window's listener decides, and has already closed it if the pointer left.
      if (rest.current?.open === true || held({ x: e.clientX, y: e.clientY })) return;
      if (!checked || blocked.current || e.buttons !== 0 || overOwnHint(e.target)) {
        close();
        return;
      }
      const from = rest.current;
      if (from === null || Math.hypot(e.clientX - from.x, e.clientY - from.y) > STILL) {
        wait(e.clientX, e.clientY, e.currentTarget);
      }
    },
    onMouseLeave: () => {
      blocked.current = false;
      if (rest.current?.open !== true) close();
    },
    onMouseDownCapture: dismiss,
    onClickCapture: dismiss,
    onContextMenuCapture: dismiss,
    onDragStartCapture: dismiss,
  };

  const menu = (
    <>
      {present &&
        at !== null &&
        createPortal(
          // What happens in here is not the list's: its keys and presses go no further.
          <div
            ref={wrap}
            className="selection-menu"
            onMouseDown={(e) => {
              e.stopPropagation();
              if (!(e.target instanceof HTMLInputElement)) e.preventDefault();
            }}
            onKeyDown={(e) => e.stopPropagation()}
            onContextMenu={(e) => e.preventDefault()}
          >
            <div
              ref={surface}
              className="context-menu-list selection-hint surface"
              data-state={open ? "open" : "closed"}
              role="menu"
              aria-label="Selection actions"
              aria-hidden={!open || undefined}
            >
              {lines.map((entry, index) => (
                <div
                  key={entry.shortcut}
                  className={open && sub?.index === index ? "context-menu-item active" : "context-menu-item"}
                  role="menuitem"
                  aria-haspopup={entry.menu === undefined ? undefined : "dialog"}
                  aria-expanded={entry.menu === undefined ? undefined : open && sub?.index === index}
                  aria-keyshortcuts={ariaKeys(entry.shortcut)}
                  // Movement, not entry: a hint drawn under a still pointer opens nothing.
                  onMouseMove={() => point(index)}
                  onClick={() => choose(index)}
                >
                  <span className="context-menu-label">{entry.label}</span>
                  <span className="context-menu-keys" aria-hidden="true">
                    <KeyChips keys={chips(entry.shortcut)} />
                  </span>
                  {entry.menu === undefined ? (
                    <span className="selection-hint-end" />
                  ) : (
                    <ChevronIcon direction="right" size={12} className="context-menu-chevron" />
                  )}
                </div>
              ))}
            </div>
            {open && sub !== null && (
              // Once the pointer is there, the line it crossed is not asked for.
              <div key={sub.index} className="selection-submenu" onMouseEnter={() => clearTimeout(aim.current)}>
                <sub.menu anchor={sub.anchor} onClose={closeSub} onDone={dismiss} />
              </div>
            )}
          </div>,
          document.body,
        )}
    </>
  );
  return { handlers, menu };
}

/**
 * The hover menu of a checked row or card: what acts on the selection, and its keys. It opens at
 * the pointer once that rests for `--delay-tooltip-rest`, never on focus and never at once after
 * a neighbour. It stays while the pointer is on the way to it, on it or on a line's menu; moving
 * elsewhere or scrolling takes it away. A click, a drag, the context menu or a key it has no use
 * for keeps it away until the pointer leaves the row. It never takes the focus: only a line's
 * menu does, and gives it back. No `aria-describedby`: it would replace the option's own
 * description while hovered.
 */
export function SelectionHint({
  lines,
  checked,
  children,
}: {
  lines: readonly SelectionLine[];
  checked: boolean;
  children: (hint: HintHandlers) => ReactNode;
}) {
  const { handlers, menu } = useHintMenu(lines, checked);
  return (
    <>
      {children(handlers)}
      {menu}
    </>
  );
}
