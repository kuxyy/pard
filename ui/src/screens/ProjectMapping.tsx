import "./ProjectMapping.css";
import { Fragment } from "react";
import type { ProjectMappingView_Serialize } from "../ipc/bindings.ts";
import type { Project } from "../store/store.ts";
import { Select } from "./Select.tsx";
import { roleMappings, withRole, type AddableRole, type RoleMapping } from "./sources-list.ts";
import { Tooltip } from "./Tooltip.tsx";

interface Props {
  project: Project;
  /** The mapping shown: the Project's own, or the one just picked while the engine saves it. */
  mapping: ProjectMappingView_Serialize;
  onChange: (mapping: ProjectMappingView_Serialize) => void;
  /** Adds the field a role lacks, with pard's options (ADR-0011 decision 4). */
  onAdd: (role: AddableRole) => void;
  /** The status option new issues start with (`null`: the Project's default; owner, 2026-12-11). */
  initialStatus: string | null;
  onInitialStatus: (optionId: string | null) => void;
  /** Opens the Workflows page of the Project at this URL, where GitHub's auto-add lives. */
  onOpenWorkflows: (url: string) => void;
  /** Reads the Project's workflows on GitHub again, for an edit made there (Issue #35). */
  onRefreshWorkflows: () => void;
}

/**
 * The settings of a chosen Project. "Fields" (ADR-0011 decision 3): which field plays status,
 * priority, cycle and estimate; a role no field plays never blocks saving, and pard adds its field
 * only when asked (decision 4). "New issues": pard's auto-add, which has no switch (decision 6),
 * the status they start with, and GitHub's own auto-add, never a step, only an option (decision 8;
 * owner, 2026-12-11). "Refresh" reads the Project's workflows on GitHub again (Issue #35): an edit
 * there moves no `ETag`.
 */
export function ProjectMapping({
  project,
  mapping,
  onChange,
  onAdd,
  initialStatus,
  onInitialStatus,
  onOpenWorkflows,
  onRefreshWorkflows,
}: Props) {
  const name = project.title || "the Project";
  const url = project.url;
  return (
    <div className="project-settings source-controls" role="group" aria-label={`Settings of ${name}`}>
      <div>
        <h3 className="project-settings-heading">Fields</h3>
        <div className="project-settings-rows">
          {roleMappings(project, mapping).map((r) => (
            <Fragment key={r.role}>
              <span className="project-settings-label">{r.label}</span>
              <div className="project-settings-value">
                <RoleField
                  role={r}
                  project={name}
                  onPick={(fieldId) => onChange(withRole(mapping, r.role, fieldId))}
                  onAdd={onAdd}
                />
              </div>
            </Fragment>
          ))}
        </div>
      </div>
      <div>
        <h3 className="project-settings-heading">New issues</h3>
        <div className="project-settings-rows described">
          <span className="project-settings-label">Auto-add</span>
          <div className="project-settings-value">Always on</div>
          <p className="project-settings-note">
            Open issues of linked repositories enter while pard is open, on its next sync (up to 5 min).
          </p>
          {project.status_options.length > 0 && (
            <>
              <Tooltip label={INITIAL_STATUS_TITLE}>
                {(trigger) => (
                  <span className="project-settings-label" {...trigger}>
                    Initial status
                  </span>
                )}
              </Tooltip>
              <div className="project-settings-value">
                {project.status_set_by_github ? (
                  <Tooltip label={SET_BY_GITHUB_TITLE}>
                    {(trigger) => <span {...trigger}>{setByGithub(project)}</span>}
                  </Tooltip>
                ) : (
                  <Select
                    className="project-settings-select"
                    aria-label={`Initial status of ${name}`}
                    data-command="Change initial status"
                    value={project.status_options.some((o) => o.id === initialStatus) ? (initialStatus ?? "") : ""}
                    options={[
                      { value: "", label: "Project default" },
                      ...project.status_options.map((o) => ({ value: o.id, label: o.name })),
                    ]}
                    onChange={(id) => onInitialStatus(id === "" ? null : id)}
                  />
                )}
              </div>
              <p className="project-settings-note">
                {project.status_set_by_github ? (
                  <>
                    To choose it here,{" "}
                    {url === null ? (
                      TURN_OFF
                    ) : (
                      <button
                        type="button"
                        className="project-settings-link"
                        data-command="Turn off Item added to project on GitHub"
                        onClick={() => onOpenWorkflows(url)}
                      >
                        {TURN_OFF}
                      </button>
                    )}
                    .
                  </>
                ) : (
                  "For issues that enter with no status."
                )}
              </p>
            </>
          )}
          {url !== null && (
            <>
              <span className="project-settings-label">GitHub workflows</span>
              <div className="project-settings-value">
                <Tooltip label="Open this Project's Workflows page on github.com, where GitHub's auto-add is turned on">
                  {(trigger) => (
                    <button
                      type="button"
                      className="button secondary"
                      aria-label={`Open GitHub workflows of ${name}`}
                      data-command="Open GitHub workflows"
                      onClick={() => onOpenWorkflows(url)}
                      {...trigger}
                    >
                      Open ↗
                    </button>
                  )}
                </Tooltip>
                <Tooltip label="Read this Project's workflows on GitHub again, for a change made there (such as Item added to project turned on or off)">
                  {(trigger) => (
                    <button
                      type="button"
                      className="button secondary"
                      aria-label={`Refresh GitHub workflows of ${name}`}
                      data-command="Refresh GitHub workflows"
                      onClick={onRefreshWorkflows}
                      {...trigger}
                    >
                      Refresh
                    </button>
                  )}
                </Tooltip>
              </div>
              <p className="project-settings-note">
                Optional. GitHub&apos;s auto-add brings issues in while pard is closed, with GitHub&apos;s status.
              </p>
            </>
          )}
        </div>
      </div>
    </div>
  );
}

/** The control of one role: the fields that can play it, and "Add" when pard can make one. */
function RoleField({
  role: { role, label, fieldId, fieldName, choices, canAdd },
  project,
  onPick,
  onAdd,
}: {
  role: RoleMapping;
  project: string;
  onPick: (fieldId: string | null) => void;
  onAdd: (role: AddableRole) => void;
}) {
  const options = [{ value: "", label: "None" }, ...choices.map((c) => ({ value: c.id, label: c.name }))];
  // A mapped field that is not among the choices still shows by its name.
  if (fieldId !== null && !choices.some((c) => c.id === fieldId)) {
    options.push({ value: fieldId, label: fieldName ?? "Unknown field" });
  }
  return (
    <>
      {options.length > 1 ? (
        <Select
          className="project-settings-select"
          aria-label={`${label} field of ${project}`}
          data-command={`Change ${label.toLowerCase()} field`}
          value={fieldId ?? ""}
          options={options}
          onChange={(id) => onPick(id === "" ? null : id)}
        />
      ) : (
        <span className="project-settings-unset">Not set</span>
      )}
      {canAdd && role !== "status" && (
        <Tooltip label={`Add the ${label} field to this Project on GitHub, with pard's ${ADD_WHAT[role]}`}>
          {(trigger) => (
            <button
              type="button"
              className="button secondary"
              aria-label={`Add the ${label} field`}
              data-command={`Add the ${label} field`}
              onClick={() => onAdd(role)}
              {...trigger}
            >
              Add
            </button>
          )}
        </Tooltip>
      )}
    </>
  );
}

/** The initial status GitHub's "Item added to project" puts, as pard learned it. */
function setByGithub(project: Project): string {
  const learned = project.status_options.find((o) => o.id === project.github_status);
  return learned === undefined ? "Set by GitHub" : `${learned.name}, set by GitHub`;
}

/** Said as a link once the Project's page is known. */
const TURN_OFF = "turn off “Item added to project” on GitHub";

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
