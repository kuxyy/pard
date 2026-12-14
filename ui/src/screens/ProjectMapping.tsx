import { useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import type { ProjectMappingView_Serialize } from "../ipc/bindings.ts";
import type { Project } from "../store/store.ts";
import {
  autoAddTitle,
  roleMappings,
  withRole,
  type AddableRole,
  type MappingRole,
  type RoleMapping,
} from "./sources-list.ts";
import { Tooltip } from "./Tooltip.tsx";
import { usePresence } from "./use-presence.ts";
import { pressed } from "../shortcuts/registry.ts";

interface Props {
  project: Project;
  /** The mapping shown: the Project's own, or the one just picked while the engine saves it. */
  mapping: ProjectMappingView_Serialize;
  onChange: (mapping: ProjectMappingView_Serialize) => void;
  /** Adds the field a role lacks, with pard's options (ADR-0011 decision 4). */
  onAdd: (role: AddableRole) => void;
  /** Whether pard adds the linked repositories' open issues to the Project (decision 6). */
  autoAdd: boolean;
  onAutoAdd: (on: boolean) => void;
  /** The repositories checked in the picker (`owner/name`): auto-add reads only those. */
  chosenRepos: readonly string[];
  /** The status option new issues start with (`null`: the Project's default; owner, 2026-12-11). */
  initialStatus: string | null;
  onInitialStatus: (optionId: string | null) => void;
  /** Opens the Workflows page of the Project at this URL, where GitHub's auto-add lives. */
  onOpenWorkflows: (url: string) => void;
  /** Reads the Project's workflows on GitHub again, for an edit made there (Issue #35). */
  onRefreshWorkflows: () => void;
}

/**
 * The discreet line under a chosen Project (ADR-0011, decision 3): which field plays status,
 * priority, cycle and estimate. One click on a role opens a small menu of the Project's fields
 * that can play it, plus None; `↑`/`↓` move, `Enter` or `Space` pick, `Esc` closes. A role no
 * field plays says "not found", with a hint, and an "Add it" button when pard can add the field
 * (decision 4, only when asked); it never blocks saving. The line ends with pard's auto-add for
 * the Project (decision 6), a quiet toggle. While a change pard made to the Project is refused,
 * the line ends with GitHub's reason. Once the Project's page is known, a note under the line
 * tells pard's auto-add from GitHub's, with a link to the Project's Workflows page: GitHub's
 * auto-add is never a step, only an option (owner, 2026-12-11). Beside it, "Refresh workflows"
 * reads the Project's workflows on GitHub again (Issue #35): an edit there moves no `ETag`.
 */
export function ProjectMapping({
  project,
  mapping,
  onChange,
  onAdd,
  autoAdd,
  onAutoAdd,
  chosenRepos,
  initialStatus,
  onInitialStatus,
  onOpenWorkflows,
  onRefreshWorkflows,
}: Props) {
  const [open, setOpen] = useState<MappingRole | "initial" | null>(null);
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
              <Tooltip label={`Add the ${r.label} field to this Project on GitHub, with pard's ${ADD_WHAT[r.role]}`}>
                {(trigger) => (
                  <button
                    type="button"
                    className="mapping-button mapping-add"
                    aria-label={`Add the ${r.label} field`}
                    data-command={`Add the ${r.label} field`}
                    onClick={() => onAdd(r.role as AddableRole)}
                    {...trigger}
                  >
                    Add it
                  </button>
                )}
              </Tooltip>
            )}
          </span>
        ))}
        <span className="mapping-part">
          <span className="mapping-separator" aria-hidden="true">
            {" · "}
          </span>
          <Tooltip label={autoAddTitle(project, autoAdd, chosenRepos)}>
            {(trigger) => (
              <button
                type="button"
                className="mapping-button"
                aria-pressed={autoAdd} data-command="Toggle auto-add"
                onClick={() => onAutoAdd(!autoAdd)}
                {...trigger}
              >
                Auto-add: {autoAdd ? "on" : "off"}
              </button>
            )}
          </Tooltip>
        </span>
        {project.status_options.length > 0 && project.status_set_by_github && (
          <span className="mapping-part">
            <span className="mapping-separator" aria-hidden="true">
              {" · "}
            </span>
            <Tooltip label={SET_BY_GITHUB_TITLE}>
              {(trigger) => (
                <span {...trigger}>Initial status: {setByGithub(project)}</span>
              )}
            </Tooltip>
          </span>
        )}
        {project.status_options.length > 0 && !project.status_set_by_github && (
          <span className="mapping-part">
            <span className="mapping-separator" aria-hidden="true">
              {" · "}
            </span>
            <RoleButton
              mapping={initialStatusMapping(project, initialStatus)}
              noneLabel="Project default"
              heading="Initial status"
              title={INITIAL_STATUS_TITLE}
              open={open === "initial"}
              onOpen={() => setOpen("initial")}
              onClose={() => setOpen(null)}
              onPick={(optionId) => {
                setOpen(null);
                if (optionId !== initialStatus) onInitialStatus(optionId);
              }}
            />
          </span>
        )}
        {project.write?.state === "Rejected" && (
          <span className="mapping-problem" role="alert">
            GitHub refused the change: {project.write.reason}
          </span>
        )}
      </div>
      {url !== null && (
        <p className="mapping-note" role="note" aria-label={`Auto-add of ${name}`}>
          pard adds issues created outside it on its next sync (about 30 s, up to 5 min in the background), only
          while it is open, and catches up when it opens. GitHub&apos;s auto-add is optional: it only helps issues
          enter while pard is closed, which matters when agents read the Project. With pard closed, issues
          GitHub&apos;s auto-add brings in get GitHub&apos;s status.
          {project.status_set_by_github &&
            " GitHub's “Item added to project” sets the initial status; turn it off there to choose it in pard."}{" "}
          <Tooltip label="Open this Project's Workflows page on github.com, where GitHub's auto-add is turned on">
            {(trigger) => (
              <button
                type="button"
                className="mapping-button mapping-link"
                onClick={() => onOpenWorkflows(url)} data-command="Open GitHub workflows"
                {...trigger}
              >
                GitHub&apos;s auto-add ↗
              </button>
            )}
          </Tooltip>
          <span className="mapping-separator" aria-hidden="true">
            {" · "}
          </span>
          <Tooltip label="Read this Project's workflows on GitHub again, for a change made there (such as Item added to project turned on or off)">
            {(trigger) => (
              <button
                type="button"
                className="mapping-button mapping-link"
                onClick={onRefreshWorkflows}
                data-command="Refresh GitHub workflows"
                {...trigger}
              >
                Refresh workflows
              </button>
            )}
          </Tooltip>
        </p>
      )}
    </>
  );
}

/** The initial status as a role of the line: the Project's status options to pick from. */
function initialStatusMapping(project: Project, initialStatus: string | null): RoleMapping {
  const chosen = project.status_options.find((o) => o.id === initialStatus);
  return {
    role: "status",
    label: "Initial status",
    fieldId: chosen?.id ?? null,
    fieldName: chosen?.name ?? null,
    choices: project.status_options.map((o) => ({ id: o.id, name: o.name })),
    canAdd: false,
  };
}

/** The initial status GitHub's "Item added to project" puts, as pard learned it. */
function setByGithub(project: Project): string {
  const learned = project.status_options.find((o) => o.id === project.github_status);
  return learned === undefined ? "Set by GitHub" : `Set by GitHub: ${learned.name}`;
}

const SET_BY_GITHUB_TITLE =
  "GitHub's \"Item added to project\" is on for this Project, so GitHub sets the status of every new item and " +
  "pard sends none; new issues start on the status pard saw it put. Turn it off on the Project's Workflows page " +
  "to choose the initial status in pard.";

const INITIAL_STATUS_TITLE =
  "The status new issues start with in this Project: the new-issue form starts on it, and pard's auto-add " +
  "sets it on every issue it adds whose status is still empty. Project default: the first option, the " +
  "Project's default.";

/** What an added field comes with, for the button's tooltip. */
const ADD_WHAT = {
  priority: "four options (Urgent, High, Medium, Low)",
  cycle: "two-week cycles from this week",
  estimate: "number field",
} as const;

interface RoleProps {
  mapping: RoleMapping;
  /** What the menu's first entry, and the button with nothing picked, say; "None" by default. */
  noneLabel?: string;
  /** The menu's heading; "<label> field" by default. */
  heading?: string;
  /** The button's tooltip, instead of the field role's. */
  title?: string;
  open: boolean;
  onOpen: () => void;
  onClose: () => void;
  onPick: (fieldId: string | null) => void;
}

function RoleButton({ mapping, noneLabel, heading, title, open, onOpen, onClose, onPick }: RoleProps) {
  const { label, fieldId, fieldName, choices } = mapping;
  const options = [{ id: null, name: noneLabel ?? "None" }, ...choices];
  const [at, setAt] = useState(0);
  const button = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const present = usePresence(open, menu);
  // Nothing picked is a missing field only for a field role.
  const missing = fieldId === null && noneLabel === undefined;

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

  // In the commit, not after paint: a click that lands first must not have its focus taken back.
  useLayoutEffect(() => {
    if (!open) return;
    const item = menu.current?.querySelectorAll<HTMLElement>("[role=menuitemradio]")[at];
    item?.focus();
    item?.scrollIntoView({ block: "nearest" });
  }, [open, at]);

  // A click anywhere else closes it.
  useLayoutEffect(() => {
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
    if (pressed(e, "menu.down", "menu.up")) {
      e.preventDefault();
      const step = pressed(e, "menu.down") ? 1 : -1;
      setAt((n) => (n + step + options.length) % options.length);
    } else if (pressed(e, "menu.choose", "menu.toggle")) {
      e.preventDefault();
      const option = options[at];
      if (option) pick(option.id);
    } else if (pressed(e, "menu.close")) {
      e.preventDefault();
      close();
    }
  };

  return (
    <span className="mapping-role">
      <Tooltip label={
          title ??
          (missing
            ? `No field plays ${label.toLowerCase()} in this Project. Click to pick one; saving works without it.`
            : `Change the field that plays ${label.toLowerCase()}`)
        }>
        {(trigger) => (
          <button
            ref={button}
            type="button"
            className={missing ? "mapping-button missing" : "mapping-button"}
            aria-haspopup="menu"
            aria-expanded={open}
            data-command={`Change ${label.toLowerCase()}`}
            onClick={() => (open ? onClose() : show())}
            {...trigger}
          >
            {label}: {fieldName ?? noneLabel ?? "not found"}
          </button>
        )}
      </Tooltip>
      {present && (
        <div
          ref={menu}
          className="menu mapping-menu surface"
          data-state={open ? "open" : "closed"}
          aria-hidden={!open || undefined}
          role="menu"
          aria-label={label}
          onKeyDown={onMenuKey}
        >
          <div className="menu-heading">{heading ?? `${label} field`}</div>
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
