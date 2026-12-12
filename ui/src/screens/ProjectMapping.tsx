import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import type { ProjectMappingView_Serialize } from "../ipc/bindings.ts";
import type { Project } from "../store/store.ts";
import { roleMappings, withRole, type AddableRole, type MappingRole, type RoleMapping } from "./sources-list.ts";

interface Props {
  project: Project;
  /** The mapping shown: the Project's own, or the one just picked while the engine saves it. */
  mapping: ProjectMappingView_Serialize;
  onChange: (mapping: ProjectMappingView_Serialize) => void;
  /** Adds the field a role lacks, with pard's options (ADR-0013 decision 4). */
  onAdd: (role: AddableRole) => void;
  /** Whether pard adds the linked repositories' open issues to the Project (decision 6). */
  autoAdd: boolean;
  onAutoAdd: (on: boolean) => void;
  /** Opens the Workflows page of the Project at this URL, where GitHub's auto-add lives. */
  onOpenWorkflows: (url: string) => void;
}

/**
 * The discreet line under a chosen Project (ADR-0013, decision 3): which field plays status,
 * priority, cycle and estimate. One click on a role opens a small menu of the Project's fields
 * that can play it, plus None; `↑`/`↓` move, `Enter` or `Space` pick, `Esc` closes. A role no
 * field plays says "not found", with a hint, and an "Add it" button when pard can add the field
 * (decision 4, only when asked); it never blocks saving. The line ends with pard's auto-add for
 * the Project (decision 6), a quiet toggle. While a change pard made to the Project is refused,
 * the line ends with GitHub's reason. Once the Project's page is known, a note under the line
 * tells pard's auto-add from GitHub's, with a link to the Project's Workflows page: GitHub's
 * auto-add is never a step, only an option (owner, 2026-12-11).
 */
export function ProjectMapping({ project, mapping, onChange, onAdd, autoAdd, onAutoAdd, onOpenWorkflows }: Props) {
  const [open, setOpen] = useState<MappingRole | null>(null);
  const roles = roleMappings(project, mapping);
  const name = project.title || "the Project";
  const url = project.url;
  return (
    <>
      <div className="mapping" aria-label={`Fields of ${name}`} role="group">
        {roles.map((r, at) => (
          <span key={r.role} className="mapping-part">
            {at > 0 && (
              <span className="mapping-separator" aria-hidden="true">
                {" · "}
              </span>
            )}
            <RoleButton
              mapping={r}
              open={open === r.role}
              onOpen={() => setOpen(r.role)}
              onClose={() => setOpen(null)}
              onPick={(fieldId) => {
                setOpen(null);
                if (fieldId !== r.fieldId) onChange(withRole(mapping, r.role, fieldId));
              }}
            />
            {r.canAdd && r.role !== "status" && " "}
            {r.canAdd && r.role !== "status" && (
              <button
                type="button"
                className="mapping-button mapping-add"
                aria-label={`Add the ${r.label} field`}
                title={`Add the ${r.label} field to this Project on GitHub, with pard's ${ADD_WHAT[r.role]}`}
                onClick={() => onAdd(r.role as AddableRole)}
              >
                Add it
              </button>
            )}
          </span>
        ))}
        <span className="mapping-part">
          <span className="mapping-separator" aria-hidden="true">
            {" · "}
          </span>
          <button
            type="button"
            className="mapping-button"
            aria-pressed={autoAdd}
            title={autoAddTitle(project, autoAdd)}
            onClick={() => onAutoAdd(!autoAdd)}
          >
            Auto-add: {autoAdd ? "on" : "off"}
          </button>
        </span>
        {project.write?.state === "Rejected" && (
          <span className="mapping-problem" role="alert">
            GitHub refused the change: {project.write.reason}
          </span>
        )}
      </div>
      {url !== null && (
        <p className="mapping-note" role="note" aria-label={`Auto-add of ${name}`}>
          pard adds issues created outside it on its next sync (about 30 s, up to 5 min in the background), only
          while it is open, and catches up when it opens. GitHub&apos;s auto-add adds them within seconds, even with
          pard closed, which matters when agents read the Project; pard then stays out of the repositories it
          covers.{" "}
          <button
            type="button"
            className="mapping-button mapping-link"
            title="Open this Project's Workflows page on github.com, where GitHub's auto-add is turned on"
            onClick={() => onOpenWorkflows(url)}
          >
            GitHub&apos;s auto-add ↗
          </button>
        </p>
      )}
    </>
  );
}

/** What the auto-add toggle does, for its tooltip. */
function autoAddTitle(project: Project, on: boolean): string {
  const [only] = project.repositories;
  const repos = project.repositories.length === 1 && only !== undefined ? only : "its linked repositories";
  const what = `the open issues of ${repos}, and new ones as they come`;
  return on
    ? `pard adds ${what}, to this Project. Click to turn it off.`
    : `Off: pard adds nothing to this Project. Click to add ${what}.`;
}

/** What an added field comes with, for the button's tooltip. */
const ADD_WHAT = {
  priority: "four options (Urgent, High, Medium, Low)",
  cycle: "two-week cycles from this week",
  estimate: "number field",
} as const;

interface RoleProps {
  mapping: RoleMapping;
  open: boolean;
  onOpen: () => void;
  onClose: () => void;
  onPick: (fieldId: string | null) => void;
}

function RoleButton({ mapping, open, onOpen, onClose, onPick }: RoleProps) {
  const { label, fieldId, fieldName, choices } = mapping;
  const options = [{ id: null, name: "None" }, ...choices];
  const [at, setAt] = useState(0);
  const button = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const missing = fieldId === null;

  const show = () => {
    setAt(Math.max(0, options.findIndex((o) => o.id === fieldId)));
    onOpen();
  };
  const close = () => {
    onClose();
    button.current?.focus();
  };
  const pick = (id: string | null) => {
    onPick(id);
    button.current?.focus();
  };

  useEffect(() => {
    if (!open) return;
    const item = menu.current?.querySelectorAll<HTMLElement>("[role=menuitemradio]")[at];
    item?.focus();
    item?.scrollIntoView({ block: "nearest" });
  }, [open, at]);

  // A click anywhere else closes it.
  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      const root = menu.current?.parentElement;
      if (root && e.target instanceof Node && !root.contains(e.target)) onClose();
    };
    window.addEventListener("mousedown", onDown);
    return () => window.removeEventListener("mousedown", onDown);
  }, [open, onClose]);

  const onMenuKey = (e: KeyboardEvent) => {
    // The menu keeps its keys from the Sources list underneath.
    e.stopPropagation();
    switch (e.key) {
      case "ArrowDown":
        e.preventDefault();
        setAt((n) => (n + 1) % options.length);
        break;
      case "ArrowUp":
        e.preventDefault();
        setAt((n) => (n - 1 + options.length) % options.length);
        break;
      case "Enter":
      case " ": {
        e.preventDefault();
        const option = options[at];
        if (option) pick(option.id);
        break;
      }
      case "Escape":
      case "Tab":
        e.preventDefault();
        close();
        break;
    }
  };

  return (
    <span className="mapping-role">
      <button
        ref={button}
        type="button"
        className={missing ? "mapping-button missing" : "mapping-button"}
        aria-haspopup="menu"
        aria-expanded={open}
        title={
          missing
            ? `No field plays ${label.toLowerCase()} in this Project. Click to pick one; saving works without it.`
            : `Change the field that plays ${label.toLowerCase()}`
        }
        onClick={() => (open ? onClose() : show())}
      >
        {label}: {fieldName ?? "not found"}
      </button>
      {open && (
        <div ref={menu} className="menu mapping-menu" role="menu" aria-label={label} onKeyDown={onMenuKey}>
          <div className="menu-heading">{label} field</div>
          {options.map((o, index) => (
            <div
              key={o.id ?? ""}
              role="menuitemradio"
              aria-checked={o.id === fieldId}
              tabIndex={index === at ? 0 : -1}
              className={index === at ? "option active" : "option"}
              onMouseEnter={() => setAt(index)}
              onClick={() => pick(o.id)}
            >
              <span className="option-label">{o.name}</span>
              <span className="spacer" />
              {o.id === fieldId && <span className="menu-check" aria-hidden="true" />}
            </div>
          ))}
        </div>
      )}
    </span>
  );
}
