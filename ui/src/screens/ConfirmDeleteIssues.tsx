import { useLayoutEffect, useRef } from "react";
import { chips } from "../shortcuts/registry.ts";
import { DialogShell } from "./DialogShell.tsx";
import { Tooltip } from "./Tooltip.tsx";

/**
 * `Delete` on an issue, or Delete in its menu: asks before deleting it on GitHub for good. The
 * focus starts on Delete, so `Delete` then `Enter` does it; `Esc` or Cancel keeps it.
 */
export function ConfirmDeleteIssues({ question, many, onDelete, onCancel }: { question: string; many: boolean; onDelete: () => void; onCancel: () => void }) {
  const remove = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => remove.current?.focus(), []);
  return (
    <DialogShell className="confirm-discard" role="alertdialog" label={question} onCancel={onCancel}>
      <span>
        {question} {many ? "They are deleted on GitHub for good, with their comments." : "It is deleted on GitHub for good, with its comments."}
      </span>
      <span className="spacer" />
      <Tooltip label="Cancel" keys={chips("dialog.cancel")}>
        {(trigger) => (
          <button type="button" className="button tertiary" onClick={onCancel} {...trigger}>
            Cancel
          </button>
        )}
      </Tooltip>
      <Tooltip label="Delete" keys={chips("dialog.confirm")}>
        {(trigger) => (
          <button ref={remove} type="button" className="button secondary danger" onClick={onDelete} {...trigger}>
            Delete
          </button>
        )}
      </Tooltip>
    </DialogShell>
  );
}
