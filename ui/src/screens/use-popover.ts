import { useLayoutEffect, type FocusEvent, type KeyboardEvent, type RefObject } from "react";
import { pressed } from "../shortcuts/registry.ts";
import { placeBox } from "./select-menu.ts";

interface Dismiss {
  open: boolean;
  /** The button and its panel's common parent: a press inside it is not "outside". */
  root: RefObject<HTMLElement | null>;
  /** Closes it; `refocus` gives the focus back to the button (Esc), not on a press elsewhere. */
  close: (refocus: boolean) => void;
  /** Tabbing out of `root` closes it too (and `Tab` inside the panel just moves on, see below). */
  closeOnBlur?: boolean;
}

/**
 * How a button's popover goes away, shared by the Display and Filter menus: a press outside
 * closes it (the lists of a <Select> inside live in <body> and count as inside), `Esc` closes it
 * and gives the focus back, and, when asked, tabbing out of it does too. Spread `rootProps` on
 * the element `root` points to, and call `escape` from the panel's key handler.
 */
export function usePopoverDismiss({ open, root, close, closeOnBlur = false }: Dismiss) {
  useLayoutEffect(() => {
    if (!open) return;
    const outside = (e: PointerEvent) => {
      if (!(e.target instanceof Element)) return;
      if (root.current?.contains(e.target) || e.target.closest(".select-menu")) return;
      close(false);
    };
    window.addEventListener("pointerdown", outside, true);
    return () => window.removeEventListener("pointerdown", outside, true);
  }, [open, root, close]);

  return {
    rootProps: closeOnBlur
      ? {
          onBlur: (e: FocusEvent<HTMLElement>) => {
            if (open && e.relatedTarget instanceof Node && !e.currentTarget.contains(e.relatedTarget)) close(false);
          },
        }
      : {},
    /** `Esc` in the panel: closes it and returns true when it was one. */
    escape: (e: KeyboardEvent): boolean => {
      // `menu.close` includes Tab: a panel of fields walks them with it and leaves by blur.
      if (!pressed(e, "menu.close") || (closeOnBlur && pressed(e, "dialog.next", "dialog.previous"))) return false;
      e.preventDefault();
      e.stopPropagation();
      close(true);
      return true;
    },
  };
}

type Size = { width: number; height: number };

/** Where a surface goes, in the window's coordinates, and the corner it grows from. */
export interface Place {
  top: number;
  left: number;
  origin: string;
}

/**
 * The one hook that applies a placement to a surface (`placeBox` decides it), after every render
 * while it is open, as its size may change, and again when the window resizes or something
 * scrolls. A surface taller than the window scrolls inside itself. `prepare` runs before the
 * surface is measured.
 */
export function usePlacement(
  open: boolean,
  surface: RefObject<HTMLElement | null>,
  place: (size: Size, view: Size) => Place | null,
  prepare?: (box: HTMLElement) => void,
) {
  useLayoutEffect(() => {
    if (!open) return;
    const apply = () => {
      const box = surface.current;
      if (box === null) return;
      prepare?.(box);
      lay(box, place);
    };
    apply();
    window.addEventListener("resize", apply);
    window.addEventListener("scroll", apply, true);
    return () => {
      window.removeEventListener("resize", apply);
      window.removeEventListener("scroll", apply, true);
    };
  });
}

/** `usePlacement` for a surface under its button: `end` puts their right edges together. */
export function usePanelPlacement(
  open: boolean,
  button: RefObject<HTMLElement | null>,
  panel: RefObject<HTMLElement | null>,
  align: "start" | "end" = "end",
) {
  usePlacement(open, panel, (size, view) => {
    const from = button.current?.getBoundingClientRect();
    return from === undefined ? null : placeBox(from, size, view, align);
  });
}

const EDGES = 16;

function lay(box: HTMLElement, place: (size: Size, view: Size) => Place | null) {
  const view = { width: window.innerWidth, height: window.innerHeight };
  const scrolled = box.scrollTop;
  // Measured from the corner with no limit of ours, so an earlier placement does not squeeze it.
  Object.assign(box.style, { top: "0px", left: "0px", right: "auto", bottom: "auto", maxHeight: "", overflowY: "" });
  const room = view.height - EDGES;
  if (box.offsetHeight > room) Object.assign(box.style, { boxSizing: "border-box", maxHeight: `${room}px`, overflowY: "auto" });
  box.scrollTop = scrolled;
  const at = place({ width: box.offsetWidth, height: box.offsetHeight }, view);
  if (at === null) return;
  // A fixed surface is laid out in the window; an absolute one in its offset parent.
  const parent = getComputedStyle(box).position === "fixed" ? undefined : box.offsetParent?.getBoundingClientRect();
  box.style.top = `${at.top - (parent?.top ?? 0)}px`;
  box.style.left = `${at.left - (parent?.left ?? 0)}px`;
  box.style.setProperty("--surface-origin", at.origin);
}
