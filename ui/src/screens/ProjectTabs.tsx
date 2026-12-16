import { useLayoutEffect, useRef, type KeyboardEvent } from "react";
import { tabStep, type ProjectTab, type TabId } from "./project-tabs.ts";
import { Tooltip } from "./Tooltip.tsx";
import { chips } from "../shortcuts/registry.ts";
import "./ProjectTabs.css";

/** The panel the tabs show, for `aria-controls`. */
export const PANEL_ID = "project-panel";

export const tabElementId = (id: TabId) => `project-tab-${id}`;

/**
 * A Project's tab row. Only the open tab is in the tab order; the arrows, `Home` and `End` open
 * the tab they move to, and the focus goes with them.
 */
export function ProjectTabs({
  tabs,
  open,
  disabled,
  onOpen,
}: {
  tabs: readonly ProjectTab[];
  open: TabId;
  /** An editor or a dialog holds the keys: leaving the tab waits for it. */
  disabled: boolean;
  onOpen: (tab: TabId) => void;
}) {
  const row = useRef<HTMLDivElement>(null);
  const moved = useRef(false);
  useLayoutEffect(() => {
    if (!moved.current) return;
    moved.current = false;
    row.current?.querySelector<HTMLElement>('[aria-selected="true"]')?.focus();
  }, [open]);

  const onKeyDown = (e: KeyboardEvent) => {
    const next = tabStep(e, tabs, open);
    if (next === null) return;
    // The list and the board behind also move with the arrows.
    e.preventDefault();
    e.stopPropagation();
    moved.current = true;
    onOpen(next);
  };

  const arrows = { label: "Previous or next tab", keys: [...chips("tabs.previous"), ...chips("tabs.next")] };
  return (
    <div ref={row} className="project-tabs" role="tablist" aria-label="Project views">
      {tabs.map((tab) => (
        <Tooltip
          key={tab.id}
          lines={[{ label: tab.label, keys: tab.id === "issues" ? chips("go.issues") : undefined }, arrows]}
        >
          {(trigger) => (
            <button
              type="button"
              role="tab"
              id={tabElementId(tab.id)}
              className="project-tab"
              aria-selected={tab.id === open}
              aria-controls={PANEL_ID}
              tabIndex={tab.id === open ? 0 : -1}
              disabled={disabled}
              onClick={() => onOpen(tab.id)}
              onKeyDown={onKeyDown}
              {...trigger}
            >
              {tab.label}
            </button>
          )}
        </Tooltip>
      ))}
    </div>
  );
}
