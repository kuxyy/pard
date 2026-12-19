import { useRef, useState } from "react";
import { ariaKeys, chips } from "../shortcuts/registry.ts";
import { Tooltip } from "./Tooltip.tsx";
import { usePresence } from "./use-presence.ts";

interface Props {
  count: number;
  /** Every shown run is already selected: Select all has nothing to add. */
  all: boolean;
  onSelectAll: () => void;
  onRerunFailed: () => void;
  onCancel: () => void;
  onClear: () => void;
}

/**
 * The selected runs' pill, floating over the bottom of the run list (docs/design.md › Bulk
 * selection): the count, then Select all, Re-run failed jobs, Cancel run and Clear.
 */
export function RunBulkPill({ count, all, onSelectAll, onRerunFailed, onCancel, onClear }: Props) {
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
      >
        <span className="selection-count num">{open ? count : last} selected</span>
        {!all && (
          <Tooltip label="Select all" keys={chips("actions.selectAll")}>
            {(trigger) => (
              <button
                type="button"
                className="button tertiary selection-action"
                aria-keyshortcuts={ariaKeys("actions.selectAll")}
                onClick={onSelectAll}
                {...trigger}
              >
                Select all
              </button>
            )}
          </Tooltip>
        )}
        <Tooltip label="Re-run failed jobs" keys={chips("actions.rerunFailed")}>
          {(trigger) => (
            <button
              type="button"
              className="button tertiary selection-action"
              aria-keyshortcuts={ariaKeys("actions.rerunFailed")}
              onClick={onRerunFailed}
              {...trigger}
            >
              Re-run failed jobs
            </button>
          )}
        </Tooltip>
        <Tooltip label="Cancel run" keys={chips("actions.cancel")}>
          {(trigger) => (
            <button
              type="button"
              className="button tertiary selection-action"
              aria-keyshortcuts={ariaKeys("actions.cancel")}
              onClick={onCancel}
              {...trigger}
            >
              Cancel run
            </button>
          )}
        </Tooltip>
        <Tooltip label="Clear" keys={chips("list.clearSelection")}>
          {(trigger) => (
            <button
              type="button"
              className="button tertiary selection-action"
              aria-keyshortcuts={ariaKeys("list.clearSelection")}
              onClick={onClear}
              {...trigger}
            >
              Clear
            </button>
          )}
        </Tooltip>
      </div>
    </div>
  );
}
