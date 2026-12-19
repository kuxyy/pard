import type { ComponentType } from "react";
import { BoardViewIcon, ListViewIcon, SplitViewIcon, TimelineViewIcon } from "../icons/GitHubIcons.tsx";
import type { Jump } from "../shortcuts/go.ts";
import { chips, type ShortcutId } from "../shortcuts/registry.ts";
import { Tooltip } from "./Tooltip.tsx";
import "./ViewSwitcher.css";

/**
 * The ways to look at a set of issues, in the order the switch shows them. Adding a view is one
 * entry here (an id, a label, an icon, what its tooltip says and the key that goes to it) plus the
 * screen part that draws it; the switch, its accessible names and its look follow from this list.
 */
export const VIEWS = [
  { id: "list", label: "List", hint: "Issues in groups, one row each", go: "go.list", Icon: ListViewIcon },
  { id: "board", label: "Board", hint: "A column per status", go: "go.board", Icon: BoardViewIcon },
  { id: "timeline", label: "Timeline", hint: "Issues on their milestone's due date", go: "go.timeline", Icon: TimelineViewIcon },
  { id: "split", label: "Split", hint: "The list beside the issue open", go: "go.split", Icon: SplitViewIcon },
] as const satisfies readonly {
  id: string;
  label: string;
  hint: string;
  go: ShortcutId;
  Icon: ComponentType<{ className?: string }>;
}[];

export type ViewId = (typeof VIEWS)[number]["id"];

/** The view a `G` jump shows: its own for the three that are views, the list for every other screen. */
export function viewOfJump(to: Jump): ViewId {
  return to === "board" || to === "timeline" || to === "split" ? to : "list";
}

interface Props {
  view: ViewId;
  onChange: (view: ViewId) => void;
}

/** The one view switch of All issues and of every pard project's page (ADR-0013). */
export function ViewSwitcher({ view, onChange }: Props) {
  return (
    <div className="view-switch" role="group" aria-label="View">
      {VIEWS.map(({ id, label, hint, go, Icon }) => (
        <Tooltip key={id} label={hint} keys={chips(go)}>
          {(trigger) => (
            <button
              type="button"
              className={`view-switch-btn${view === id ? " active" : ""}`}
              aria-pressed={view === id}
              onClick={() => onChange(id)}
              {...trigger}
            >
              <Icon className="view-switch-icon" />
              {label}
            </button>
          )}
        </Tooltip>
      ))}
    </div>
  );
}
