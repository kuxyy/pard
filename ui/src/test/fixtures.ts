// Engine answers for the unit tests, in the shapes of src/ipc/bindings.ts.

import type {
  MappedPriorityOptionView,
  MappedStatusOptionView,
  ProjectFieldView,
} from "../ipc/bindings.ts";
import type { Comment, Issue, Project, ProjectItem } from "../store/store.ts";

/** Issue `number` of kuxyy/pard, open, with nothing set. */
export function issue(number: number, extra: Partial<Issue> = {}): Issue {
  return {
    node_id: `I_${number}`,
    repo: "kuxyy/pard",
    number,
    title: `Issue ${number}`,
    body: "",
    state: "Open",
    labels: [],
    assignees: [],
    updated_at: "2026-12-09T00:00:00Z",
    sub_issues: [],
    blocked_by: [],
    write: null,
    ...extra,
  };
}

/** Comment `id` on issue `number` of kuxyy/pard, written at minute `minute` of 2026-12-09. */
export function comment(id: number, number: number, minute: number, extra: Partial<Comment> = {}): Comment {
  const at = `2026-12-09T${String(Math.floor(minute / 60)).padStart(2, "0")}:${String(minute % 60).padStart(2, "0")}:00Z`;
  return {
    node_id: `IC_${id}`,
    repo: "kuxyy/pard",
    issue_number: number,
    author_login: "octo",
    author_avatar_url: "",
    body: `Comment ${id}`,
    created_at: at,
    updated_at: at,
    write: null,
    ...extra,
  };
}

/** The item of issue `I_${number}` in `project`, with these field values. */
export function item(number: number, project: string, fields: Record<string, string>): ProjectItem {
  return {
    node_id: `PVTI_${project}_${number}`,
    project_id: project,
    content_id: `I_${number}`,
    fields,
    updated_at: "2026-12-09T00:00:00Z",
    write: null,
  };
}

/** A single-select field with these options. */
export function selectField(id: string, name: string, options: readonly string[]): ProjectFieldView {
  return {
    id,
    name,
    data_type: "SingleSelect",
    options: options.map((o, at) => ({ id: `${id}_${at}`, name: o })),
    iterations: [],
  };
}

/** An iteration field with these iterations, a week apart. */
export function iterationField(id: string, name: string, titles: readonly string[]): ProjectFieldView {
  return {
    id,
    name,
    data_type: "Iteration",
    options: [],
    iterations: titles.map((title, at) => ({
      id: `${id}_${at}`,
      title,
      start_date: `2026-12-${String(1 + 7 * at).padStart(2, "0")}`,
      duration: 7,
    })),
  };
}

/**
 * A chosen Project with its fields read: `status` options (name and meaning), `priority`
 * options (name and level) on the field named `priorityName`, and cycles on `cycleName`.
 */
export function project(
  id: string,
  title: string,
  options: {
    status?: readonly [string, MappedStatusOptionView["meaning"]][];
    priorityName?: string | null;
    priority?: readonly [string, MappedPriorityOptionView["level"]][];
    cycleName?: string | null;
    cycles?: readonly string[];
    extraFields?: readonly ProjectFieldView[];
    repositories?: readonly string[];
  } = {},
): Project {
  const status = options.status ?? [];
  const priority = options.priority ?? [];
  const priorityName = options.priorityName === undefined ? "Priority" : options.priorityName;
  const cycleName = options.cycleName ?? null;
  const fields: ProjectFieldView[] = [
    selectField(`${id}_status`, "Status", status.map(([n]) => n)),
    ...(priorityName === null ? [] : [selectField(`${id}_priority`, priorityName, priority.map(([n]) => n))]),
    ...(cycleName === null ? [] : [iterationField(`${id}_cycle`, cycleName, options.cycles ?? [])]),
    ...(options.extraFields ?? []),
  ];
  return {
    id,
    title,
    fields,
    mapping: {
      status_field_id: `${id}_status`,
      priority_field_id: priorityName === null ? null : `${id}_priority`,
      cycle_field_id: cycleName === null ? null : `${id}_cycle`,
      estimate_field_id: null,
    },
    status_field_name: "Status",
    priority_field_name: priorityName,
    cycle_field_name: cycleName,
    estimate_field_name: null,
    status_options: status.map(([name, meaning], at) => ({ id: `${id}_status_${at}`, name, meaning })),
    priority_options: priority.map(([name, level], at) => ({ id: `${id}_priority_${at}`, name, level })),
    iterations: cycleName === null ? [] : (fields.find((f) => f.data_type === "Iteration")?.iterations ?? []),
    fields_loaded: true,
    repositories: [...(options.repositories ?? ["kuxyy/pard"])],
    url: "https://github.com/users/kuxyy/projects/1",
    auto_add: true,
    initial_status: null,
    status_set_by_github: false,
    github_status: null,
    write: null,
  };
}

/** A chosen Project whose fields were not read yet. */
export function unreadProject(id: string, title = ""): Project {
  return {
    id,
    title,
    fields: [],
    mapping: { status_field_id: null, priority_field_id: null, cycle_field_id: null, estimate_field_id: null },
    status_field_name: null,
    priority_field_name: null,
    cycle_field_name: null,
    estimate_field_name: null,
    status_options: [],
    priority_options: [],
    iterations: [],
    fields_loaded: false,
    repositories: [],
    url: null,
    auto_add: true,
    initial_status: null,
    status_set_by_github: false,
    github_status: null,
    write: null,
  };
}
