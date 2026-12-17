import type { KeyboardEvent, ReactNode, RefObject } from "react";
import { pressed } from "../shortcuts/registry.ts";

interface Props {
  /** The id of the title that names the dialog. */
  titleId: string;
  /** The dialog's own look (its measurements); the shell adds `dialog`. */
  className: string;
  rootRef?: RefObject<HTMLElement | null>;
  onKeyDown: (e: KeyboardEvent) => void;
  children: ReactNode;
  /** Drawn over the backdrop beside the dialog: its menus. */
  after?: ReactNode;
}

/**
 * The frame of the app's dialogs that hold the keys and the sidebar (the project editor, the
 * project sync): the scrim, the modal surface and the key handler. What goes in is the dialog's.
 */
export function DialogShell({ titleId, className, rootRef, onKeyDown, children, after }: Props) {
  return (
    <div className="dialog-backdrop">
      <div className="scrim" data-state="open" />
      <section
        ref={rootRef}
        className={`${className} dialog`}
        data-state="open"
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        onKeyDown={onKeyDown}
      >
        {children}
      </section>
      {after}
    </div>
  );
}

/** Tab stays inside the dialog. */
export function trapTab(e: KeyboardEvent, dialog: HTMLElement | null) {
  const found = dialog?.querySelectorAll<HTMLElement>(
    "a[href], button:not(:disabled), input:not(:disabled), [tabindex='0']",
  );
  if (found === undefined || found.length === 0) return;
  const first = found[0];
  const last = found[found.length - 1];
  const shift = pressed(e, "dialog.previous");
  if (shift && document.activeElement === first) {
    e.preventDefault();
    last?.focus();
  } else if (!shift && document.activeElement === last) {
    e.preventDefault();
    first?.focus();
  }
}
