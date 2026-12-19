import type { ComponentType } from "react";
import { BoardViewIcon, ListViewIcon } from "../icons/GitHubIcons.tsx";
import "./ViewSwitcher.css";

/**
 * The ways to look at a set of issues, in the order the switch shows them. Adding a view is one
 * entry here (an id, a label and an icon) plus the screen part that draws it; the switch, its
 * accessible names and its look follow from this list.
 */
export const VIEWS = [
  { id: "list", label: "List", Icon: ListViewIcon },
  { id: "board", label: "Board", Icon: BoardViewIcon },
] as const satisfies readonly { id: string; label: string; Icon: ComponentType<{ className?: string }> }[];

export type ViewId = (typeof VIEWS)[number]["id"];

interface Props {
  view: ViewId;
  onChange: (view: ViewId) => void;
}

/** The one view switch of All issues and of every pard project's page (ADR-0013). */
export function ViewSwitcher({ view, onChange }: Props) {
  return (
    <div className="view-switch" role="group" aria-label="View">
      {VIEWS.map(({ id, label, Icon }) => (
        <button
          key={id}
          type="button"
          className={`view-switch-btn${view === id ? " active" : ""}`}
          aria-pressed={view === id}
          onClick={() => onChange(id)}
        >
          <Icon className="view-switch-icon" />
          {label}
        </button>
      ))}
    </div>
  );
}
