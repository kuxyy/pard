import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import { pressed } from "../shortcuts/registry.ts";

interface Props {
  /** The id of the title that names the dialog; `label` names it when no title is on screen. */
  titleId?: string;
  label?: string;
  /** `alertdialog` for a question that waits for an answer. */
  role?: "dialog" | "alertdialog";
  /** The dialog's own look (its measurements); the shell adds `dialog`. */
  className: string;
  rootRef?: RefObject<HTMLElement | null>;
  /**
   * `Esc`, once nothing inside took it first (a menu, a select, the icon grid): leaves, or asks. A
   * dialog whose fields own `Esc` (the new issue's editor asks before it drops text) leaves it out.
   */
  onCancel?: () => void;
  /** The dialog's own keys, besides `Esc` and `Tab`. */
  onKeyDown?: (e: KeyboardEvent) => void;
  /** Where the focus goes back to when what had it before the dialog opened is gone. */
  fallback?: string;
  children: ReactNode;
  /** Drawn over the backdrop beside the dialog: its menus. */
  after?: ReactNode;
}

/**
 * The frame of the app's dialogs: the scrim, the modal surface, `Esc` to close, `Tab` kept inside,
 * and the focus given back, when the dialog goes, to what had it when it came. What goes in is the
 * dialog's.
 */
export function DialogShell({
  titleId,
  label,
  role = "dialog",
  className,
  rootRef,
  onCancel,
  onKeyDown,
  fallback,
  children,
  after,
}: Props) {
  const own = useRef<HTMLElement | null>(null);
  const root = rootRef ?? own;
  // Read while rendering: the dialog's own fields take the focus right after, before any effect.
  const [opener] = useState(() => (document.activeElement instanceof HTMLElement ? document.activeElement : null));

  useEffect(
    () => () => {
      requestAnimationFrame(() => {
        // Strict Mode leaves and enters again with the same element: the dialog is still there.
        if (root.current?.isConnected === true) return;
        // Another dialog opened within the frame (a form saved, the next one asked for at once): the
        // focus is its fields' now, and giving it back to the page would lose what is typed there.
        if (document.activeElement?.closest('[role="dialog"], [role="alertdialog"]') != null) return;
        const target = opener?.isConnected === true ? opener : fallback === undefined ? null : document.querySelector<HTMLElement>(fallback);
        target?.focus();
      });
    },
    [opener, fallback, root],
  );

  const handleKey = (e: KeyboardEvent) => {
    // A menu or a select that is open takes its keys and stops them here: Esc closes it first.
    onKeyDown?.(e);
    if (onCancel !== undefined && pressed(e, "dialog.cancel")) {
      e.preventDefault();
      e.stopPropagation();
      onCancel();
    } else if (pressed(e, "dialog.next", "dialog.previous")) {
      trapTab(e, root.current);
    }
  };

  return (
    <div className="dialog-backdrop">
      <div className="scrim" data-state="open" />
      <section
        ref={root}
        className={`${className} dialog`}
        data-state="open"
        role={role}
        aria-modal="true"
        aria-labelledby={titleId}
        aria-label={label}
        onKeyDown={handleKey}
      >
        {children}
      </section>
      {after}
    </div>
  );
}

/** Tab stays inside the dialog. */
function trapTab(e: KeyboardEvent, dialog: HTMLElement | null) {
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
