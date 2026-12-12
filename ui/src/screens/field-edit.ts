import type { FieldRoleView, ItemWriteView } from "../ipc/bindings.ts";
import { issueByKey, projectById, type Project, type ProjectItem, type Store } from "../store/store.ts";
import {
  field,
  NO_STATUS,
  orderedItems,
  projectPriorityLevel,
  projectStatusTone,
  statusTone,
  type PriorityLevel,
  type StatusTone,
} from "./issue-list.ts";

// Setting an issue's status or priority (docs/prd.md › Keyboard: S and P). Pure: the menu only
// renders what these functions return.

export type FieldRole = FieldRoleView;

/** One option of the status or priority menu; `id` is `null` for the option that clears it. */
export interface FieldChoice {
  id: string | null;
  name: string;
  /** The marker: a status icon for the status menu, a priority icon for the priority menu. */
  tone: StatusTone | null;
  level: PriorityLevel | null;
}

/** Where a change to the issue's status or priority goes. */
export interface EditTarget {
  issueId: string;
  key: string;
  itemId: string;
  projectId: string;
  projectTitle: string;
  role: FieldRole;
  /** The Project's field that plays the role, by name: what the item's `fields` holds. */
  fieldName: string;
  /** The Project's options in its order, with the clearing option (first for priority, last for status). */
  choices: FieldChoice[];
  /** The option shown now; the clearing option when the field is empty. */
  current: FieldChoice;
}

/** A target, or why S or P cannot open its menu for this issue. */
export type EditPlan = { kind: "menu"; target: EditTarget } | { kind: "note"; text: string };

export const NO_PRIORITY_NAME = "No priority";

/**
 * Where `S` (status) or `P` (priority) acts for the issue `key`: its item in the first chosen
 * Project, in source order, that holds it (the one the list and the detail show, ADR-0011).
 * When there is none, or that Project has no such field, a short note says so instead.
 */
export function editPlan(store: Store, key: string, role: FieldRole, projectOrder: readonly string[]): EditPlan {
  const issue = issueByKey(store, key);
  if (issue === undefined) return { kind: "note", text: `${key} is not loaded.` };
  const what = role === "Status" ? "status" : "priority";
  const item = orderedItems(store, issue.node_id, projectOrder)[0];
  if (item === undefined) {
    return { kind: "note", text: `${key} is in no chosen Project, so it has no ${what} to set.` };
  }
  const project = projectById(store, item.project_id);
  const title = project?.title || "Its Project";
  if (project === undefined || !project.fields_loaded) {
    return { kind: "note", text: `${title}'s fields are not read yet. Try again after the next sync.` };
  }
  const fieldName = role === "Status" ? project.status_field_name : project.priority_field_name;
  const choices = role === "Status" ? statusChoices(project) : priorityChoices(project);
  if (fieldName === null || choices.length === 1) {
    return { kind: "note", text: `${title} has no ${what} field. Choose one in Sources.` };
  }
  const value = field(item.fields, fieldName);
  const none = choices.find((c) => c.id === null) as FieldChoice;
  const current = value === null ? none : (choices.find((c) => c.id !== null && same(c.name, value)) ?? none);
  return {
    kind: "menu",
    target: {
      issueId: issue.node_id,
      key,
      itemId: item.node_id,
      projectId: item.project_id,
      projectTitle: title,
      role,
      fieldName,
      choices,
      current,
    },
  };
}

function statusChoices(project: Project): FieldChoice[] {
  return [
    ...project.status_options.map((o) => ({
      id: o.id,
      name: o.name,
      tone: projectStatusTone(project, o.name),
      level: null,
    })),
    { id: null, name: NO_STATUS, tone: statusTone(NO_STATUS), level: null },
  ];
}

function priorityChoices(project: Project): FieldChoice[] {
  return [
    { id: null, name: NO_PRIORITY_NAME, tone: null, level: "none" },
    ...project.priority_options.map((o) => ({
      id: o.id,
      name: o.name,
      tone: null,
      level: projectPriorityLevel(project, o.name),
    })),
  ];
}

/** The choices whose name holds `text`, ignoring case and accents; blank keeps them all. */
export function filterChoices<T extends { name: string }>(choices: readonly T[], text: string): T[] {
  const wanted = fold(text.trim());
  if (wanted === "") return [...choices];
  return choices.filter((c) => fold(c.name).includes(wanted));
}

/**
 * The store as it is once the change is made: the item shows the chosen option and a pending
 * write, at once, before the engine answers (ADR-0005 point 1). The engine's `changed` then
 * replaces the item with its own copy, which is the same.
 */
export function withChange(store: Store, target: EditTarget, choice: FieldChoice): Store {
  const item = store.items.get(target.itemId);
  if (item === undefined) return store;
  const fields: Record<string, string> = {};
  for (const [name, value] of Object.entries(item.fields)) {
    if (!same(name, target.fieldName)) fields[name] = value;
  }
  if (choice.id !== null) fields[target.fieldName] = choice.name;
  const changed: ProjectItem = { ...item, fields, write: { state: "Pending" } };
  const items = new Map(store.items);
  items.set(item.node_id, changed);
  return { ...store, items };
}

/** What the row and the detail say about the latest change made in pard. */
export interface WriteNote {
  /** `sending`: waiting for GitHub, or trying again; `refused`: GitHub said no, the value went back. */
  kind: "sending" | "refused";
  /** One line for people. */
  text: string;
}

export function writeNote(write: ItemWriteView | null | undefined): WriteNote | null {
  switch (write?.state) {
    case undefined:
      return null;
    case "Pending":
      return { kind: "sending", text: "Saving to GitHub…" };
    case "Retrying":
      return { kind: "sending", text: `Not saved yet, trying again: ${write.error}` };
    case "Rejected":
      return { kind: "refused", text: `GitHub refused the change: ${write.reason}` };
  }
}

function same(a: string, b: string): boolean {
  return a.trim().toLowerCase() === b.trim().toLowerCase();
}

function fold(text: string): string {
  return text.normalize("NFD").replace(/\p{Diacritic}/gu, "").toLowerCase();
}
