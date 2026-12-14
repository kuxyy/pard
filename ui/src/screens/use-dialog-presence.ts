// A dialog that leaves with motion (base.css › Surfaces and motion) and still starts fresh each
// time it opens.

import { useState, type RefObject } from "react";
import { usePresence } from "./use-presence.ts";

/**
 * `present` keeps the dialog rendered until its exit ends; `opening` is the key that gives each
 * opening new state, one that interrupts the exit included.
 */
export function useDialogPresence(open: boolean, dialog: RefObject<HTMLElement | null>) {
  const [last, setLast] = useState({ open, opening: 0 });
  if (last.open !== open) setLast({ open, opening: last.opening + (open ? 1 : 0) });
  return { present: usePresence(open, dialog), opening: last.opening };
}
