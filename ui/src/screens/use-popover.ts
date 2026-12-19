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

/**
 * Lays an absolutely positioned panel out under its button, its right edge on the button's, or
 * above the button when the window has no room below (`placeBox`). Runs after every render, as
 * the panel's size may change while it is open.
 */
export function usePanelPlacement(open: boolean, button: RefObject<HTMLElement | null>, panel: RefObject<HTMLElement | null>) {
  useLayoutEffect(() => {
    if (open) lay(button.current, panel.current);
  });
}

function lay(anchor: HTMLElement | null, box: HTMLElement | null) {
  const from = anchor?.getBoundingClientRect();
  const parent = box?.offsetParent?.getBoundingClientRect();
  if (!box || !from || !parent) return;
  const width = box.offsetWidth;
  const { top, left } = placeBox(
    { left: from.right - width, top: from.top, bottom: from.bottom },
    { width, height: box.offsetHeight },
    { width: window.innerWidth, height: window.innerHeight },
  );
  box.style.right = "auto";
  box.style.top = `${top - parent.top}px`;
  box.style.left = `${left - parent.left}px`;
  box.style.setProperty("--surface-origin", top < from.top ? "bottom right" : "top right");
}
