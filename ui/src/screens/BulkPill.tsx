import { useRef, useState, type ReactNode } from "react";
import { ariaKeys, chips, type ShortcutId } from "../shortcuts/registry.ts";
import { Tooltip } from "./Tooltip.tsx";
import { usePresence } from "./use-presence.ts";
import "./BulkPill.css";

interface Props {
  count: number;
  /** A bulk command is in flight: every button waits for it. */
  busy?: boolean;
  onClear: () => void;
  /** The pill's own buttons (`<BulkAction>`), between the count and Clear. */
  children?: ReactNode;
}

/**
 * The bulk selection's pill (docs/design.md › Bulk selection), floating over the bottom of a list
 * or board: the count, the screen's actions and Clear. The issue list and Actions share it.
 */
export function BulkPill({ count, busy = false, onClear, children }: Props) {
  const ref = useRef<HTMLDivElement>(null);
  const open = count > 0;
  const present = usePresence(open, ref);
  // What it says while it leaves: the last selection, not "0 selected".
  const [last, setLast] = useState(count);
  if (open && last !== count) setLast(count);
  if (!present) return null;
  return (
    <div className="selection-dock">
      <div
        ref={ref}
        className="selection-pill surface"
        data-state={open ? "open" : "closed"}
        inert={!open}
        role="toolbar"
        aria-label="Bulk actions"
        aria-busy={busy}
      >
        <span className="selection-count num">{open ? count : last} selected</span>
        {children}
        <BulkAction label="Clear" shortcut="list.clearSelection" disabled={busy} onClick={onClear} />
      </div>
    </div>
  );
}

/** One of the pill's buttons: its shortcut goes in the tooltip. */
export function BulkAction({
  label,
  shortcut,
  disabled = false,
  onClick,
}: {
  label: string;
  shortcut: ShortcutId;
  disabled?: boolean;
  onClick: () => void;
}) {
  return (
    <Tooltip label={label} keys={chips(shortcut)}>
      {(trigger) => (
        <button
          type="button"
          className="button tertiary selection-action"
          aria-keyshortcuts={ariaKeys(shortcut)}
          disabled={disabled}
          onClick={onClick}
          {...trigger}
        >
          {label}
        </button>
      )}
    </Tooltip>
  );
}
