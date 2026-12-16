import type { FieldRoleView, ItemWriteView, PriorityLevelView, StatusMeaningView } from "../ipc/bindings.ts";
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

// Setting one or many issues' status or priority (docs/prd.md › Keyboard: S and P). Pure: the
// menu only renders what these functions return.

export type FieldRole = FieldRoleView;

/** One option of the status or priority menu; `id` is `null` for the option that clears it. */
export interface FieldChoice {
  id: string | null;
  name: string;
  /** The marker: a status icon for the status menu, a priority icon for the priority menu. */
  tone: StatusTone | null;
  level: PriorityLevel | null;
  /** Semantic status meaning, used to map choices across Projects with different option names. */
  meaning?: StatusMeaningView | null;
  /** Semantic priority level view, used to map choices across Projects with different option names. */
  priorityLevel?: PriorityLevelView | null;
}

/** Where a change to one issue's status or priority goes. */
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

/** One eligible issue in a bulk status or priority edit, with its own Project's options. */
export interface BulkItemTarget {
  issueId: string;
  key: string;
  itemId: string;
  projectId: string;
  projectTitle: string;
  fieldName: string;
  /** Current value name on this item, or `null` when unset. */
  currentValue: string | null;
  /** This Project's options for `role`, used to resolve the right optionId per Project. */
  options: readonly ProjectOption[];
}

interface ProjectOption {
  id: string;
  name: string;
  meaning: StatusMeaningView | null;
  priorityLevel: PriorityLevelView | null;
}

/** Where a bulk (or single-issue) status or priority menu goes. */
export interface BulkEditTarget {
  /** Human label for the menu's accessible name: `owner/name#1` for one issue, `N issues` for many. */
  label: string;
  /** Stable key for React remounting when the target changes. */
  menuKey: string;
  role: FieldRole;
  /** Accessible name of the options list (`Status`, `Priority`, or the Project's field name). */
  fieldName: string;
  choices: FieldChoice[];
  /** Shared current option when all eligible items have the same value; `null` when mixed. */
  current: FieldChoice | null;
  items: BulkItemTarget[];
  /** Selected issues that cannot take this field (no chosen Project, fields not loaded, no field). */
  skipped: number;
}

/** A bulk target, or why S or P cannot open its menu for these issues. */
export type BulkEditPlan = { kind: "menu"; target: BulkEditTarget } | { kind: "note"; text: string };

/** One resolved write for an individual issue in a bulk field change. */
export interface ResolvedBulkChange {
  issueId: string;
  itemId: string;
  projectId: string;
  fieldName: string;
  optionId: string | null;
  /** Option name in this item's Project (`null` when clearing). */
  optionName: string | null;
}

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
    const why = store.workflowProject === undefined ? "in no chosen Project" : "not in this Project yet";
    return { kind: "note", text: `${key} is ${why}, so it has no ${what} to set.` };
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
      meaning: o.meaning,
      priorityLevel: null,
    })),
    { id: null, name: NO_STATUS, tone: statusTone(NO_STATUS), level: null, meaning: null, priorityLevel: null },
  ];
}

function priorityChoices(project: Project): FieldChoice[] {
  return [
    { id: null, name: NO_PRIORITY_NAME, tone: null, level: "none", meaning: null, priorityLevel: null },
    ...project.priority_options.map((o) => ({
      id: o.id,
      name: o.name,
      tone: null,
      level: projectPriorityLevel(project, o.name),
      meaning: null,
      priorityLevel: o.level,
    })),
  ];
}

function projectOptions(project: Project, role: FieldRole): ProjectOption[] {
  return role === "Status"
    ? project.status_options.map((o) => ({ id: o.id, name: o.name, meaning: o.meaning, priorityLevel: null }))
    : project.priority_options.map((o) => ({ id: o.id, name: o.name, meaning: null, priorityLevel: o.level }));
}

/**
 * Plans a bulk (or single-issue) `S` or `P` menu for `keys`.
 *
 * - Single issue: preserves the exact single-issue menu and error messages of `editPlan`.
 * - Multiple issues across one or more Projects: collects all eligible items, deduplicates menu
 *   choices across their Projects in `projectOrder` order, and marks `current` only when every
 *   eligible item shares the same value.
 */
export function bulkEditPlan(
  store: Store,
  keys: readonly string[],
  role: FieldRole,
  projectOrder: readonly string[],
): BulkEditPlan {
  if (keys.length === 0) return { kind: "note", text: "No issues selected." };
  if (keys.length === 1) {
    const key = keys[0] as string;
    const single = editPlan(store, key, role, projectOrder);
    if (single.kind === "note") return single;
    const { target } = single;
    const project = projectById(store, target.projectId);
    const item = store.items.get(target.itemId);
    return {
      kind: "menu",
      target: {
        label: target.key,
        menuKey: `${target.key} ${role}`,
        role,
        fieldName: target.fieldName,
        choices: target.choices,
        current: target.current,
        items: [
          {
            issueId: target.issueId,
            key: target.key,
            itemId: target.itemId,
            projectId: target.projectId,
            projectTitle: target.projectTitle,
            fieldName: target.fieldName,
            currentValue: item ? field(item.fields, target.fieldName) : null,
            options: project ? projectOptions(project, role) : [],
          },
        ],
        skipped: 0,
      },
    };
  }

  const items: BulkItemTarget[] = [];
  const projectsInvolved = new Map<string, Project>();
  let skipped = 0;
  for (const key of keys) {
    const issue = issueByKey(store, key);
    if (issue === undefined) {
      skipped++;
      continue;
    }
    const item = orderedItems(store, issue.node_id, projectOrder)[0];
    if (item === undefined) {
      skipped++;
      continue;
    }
    const project = projectById(store, item.project_id);
    if (project === undefined || !project.fields_loaded) {
      skipped++;
      continue;
    }
    const fieldName = role === "Status" ? project.status_field_name : project.priority_field_name;
    const opts = projectOptions(project, role);
    if (fieldName === null || opts.length === 0) {
      skipped++;
      continue;
    }
    projectsInvolved.set(project.id, project);
    items.push({
      issueId: issue.node_id,
      key,
      itemId: item.node_id,
      projectId: project.id,
      projectTitle: project.title || "Its Project",
      fieldName,
      currentValue: field(item.fields, fieldName),
      options: opts,
    });
  }

  const what = role === "Status" ? "status" : "priority";
  if (items.length === 0) {
    const none = `None of the ${keys.length} selected issues`;
    if (store.workflowProject !== undefined && keys.every((k) => notInProject(store, k, projectOrder))) {
      return { kind: "note", text: `${none} are in this Project yet, so they have no ${what} to set.` };
    }
    return { kind: "note", text: `${none} have a ${what} field to set.` };
  }

  // Order distinct Projects by `projectOrder`, then any others.
  const orderedProjects = [...projectsInvolved.values()].sort((a, b) => {
    const ra = projectOrder.indexOf(a.id);
    const rb = projectOrder.indexOf(b.id);
    return (ra === -1 ? projectOrder.length : ra) - (rb === -1 ? projectOrder.length : rb);
  });

  const choices = mergeChoices(orderedProjects, role);
  const none = choices.find((c) => c.id === null) as FieldChoice;
  const resolvedCurrents = items.map((it) => {
    if (it.currentValue === null) return none;
    return choices.find((c) => c.id !== null && same(c.name, it.currentValue as string)) ?? null;
  });
  const firstCurrent = resolvedCurrents[0] ?? null;
  const current =
    firstCurrent !== null && resolvedCurrents.every((c) => c === firstCurrent) ? firstCurrent : null;
  const distinctFieldNames = new Set(items.map((it) => it.fieldName));
  const fieldName =
    distinctFieldNames.size === 1
      ? (items[0]?.fieldName ?? (role === "Status" ? "Status" : "Priority"))
      : role === "Status"
        ? "Status"
        : "Priority";

  return {
    kind: "menu",
    target: {
      label: `${keys.length} issues`,
      menuKey: `bulk:${keys.length}:${role}:${orderedProjects.map((p) => p.id).join(",")}`,
      role,
      fieldName,
      choices,
      current,
      items,
      skipped,
    },
  };
}

function notInProject(store: Store, key: string, projectOrder: readonly string[]): boolean {
  const issue = issueByKey(store, key);
  return issue !== undefined && orderedItems(store, issue.node_id, projectOrder).length === 0;
}

function mergeChoices(projects: readonly Project[], role: FieldRole): FieldChoice[] {
  const seen = new Set<string>();
  const nonEmpty: FieldChoice[] = [];
  for (const project of projects) {
    const list = role === "Status" ? statusChoices(project) : priorityChoices(project);
    for (const choice of list) {
      if (choice.id === null) continue;
      const key = choice.name.trim().toLowerCase();
      if (!seen.has(key)) {
        seen.add(key);
        nonEmpty.push(choice);
      }
    }
  }
  return role === "Status"
    ? [...nonEmpty, { id: null, name: NO_STATUS, tone: statusTone(NO_STATUS), level: null, meaning: null, priorityLevel: null }]
    : [{ id: null, name: NO_PRIORITY_NAME, tone: null, level: "none", meaning: null, priorityLevel: null }, ...nonEmpty];
}

/**
 * Resolves a picked menu choice to the right `optionId` and `optionName` for each item's own
 * Project:
 * 1. Clearing choice (`id === null`) clears every eligible item that is currently set.
 * 2. Exact option name match (case-insensitive) in the item's Project.
 * 3. Semantic fallback only when the meaning or level identifies exactly one option.
 * 4. Otherwise skipped (never sends an optionId belonging to another Project).
 */
export function resolveBulkChoice(
  target: BulkEditTarget,
  choice: FieldChoice,
): { updates: ResolvedBulkChange[]; unchanged: number; skipped: number } {
  const updates: ResolvedBulkChange[] = [];
  let unchanged = 0;
  let skipped = target.skipped;

  for (const item of target.items) {
    if (choice.id === null) {
      if (item.currentValue === null) {
        unchanged++;
        continue;
      }
      updates.push({
        issueId: item.issueId,
        itemId: item.itemId,
        projectId: item.projectId,
        fieldName: item.fieldName,
        optionId: null,
        optionName: null,
      });
      continue;
    }

    let matched = item.options.find((o) => same(o.name, choice.name));
    if (!matched) {
      const alternatives = item.options.filter((option) => target.role === "Status"
        ? choice.meaning != null && option.meaning === choice.meaning
        : choice.priorityLevel != null && option.priorityLevel === choice.priorityLevel);
      if (alternatives.length === 1) matched = alternatives[0];
    }

    if (matched === undefined) {
      skipped++;
      continue;
    }
    if (item.currentValue !== null && same(item.currentValue, matched.name)) {
      unchanged++;
      continue;
    }
    updates.push({
      issueId: item.issueId,
      itemId: item.itemId,
      projectId: item.projectId,
      fieldName: item.fieldName,
      optionId: matched.id,
      optionName: matched.name,
    });
  }

  return { updates, unchanged, skipped };
}

/**
 * Applies all resolved bulk field changes in a single store update (one `Map` clone, one render)
 * so bulk actions on 50+ issues show immediately within the 50 ms budget (ADR-0005).
 */
export function withBulkChanges(store: Store, updates: readonly ResolvedBulkChange[]): Store {
  if (updates.length === 0) return store;
  const items = new Map(store.items);
  let changedAny = false;
  for (const u of updates) {
    const item = items.get(u.itemId);
    if (item === undefined) continue;
    const fields: Record<string, string> = {};
    for (const [name, value] of Object.entries(item.fields)) {
      if (!same(name, u.fieldName)) fields[name] = value;
    }
    if (u.optionId !== null && u.optionName !== null) fields[u.fieldName] = u.optionName;
    items.set(item.node_id, { ...item, fields, write: { state: "Pending" } });
    changedAny = true;
  }
  return changedAny ? { ...store, items } : store;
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
