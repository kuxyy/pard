import { FilterChips, FilterMenu, type MenuField } from "./FilterMenu.tsx";
import { FILTER_FIELDS, fieldName, filterChips, NO_MENU_FILTERS, type FilterField } from "./issue-filters.ts";
import { NO_MILESTONE, NO_PRIORITY, type Filters } from "./issue-list.ts";

export interface FilterOptions {
  statuses: readonly string[];
  labels: readonly string[];
  priorities: readonly string[];
  milestones: readonly string[];
  /** The repositories in view, or `null` when there is only one. */
  repos: readonly string[] | null;
}

interface Props {
  filters: Filters;
  options: FilterOptions;
  onChange: (patch: Partial<Filters>) => void;
  /** Opens the menu on one field (the command palette's "Filter by …"); a new `nonce` each time. */
  request: { field: FilterField; nonce: number } | null;
}

const LABELS: Readonly<Record<FilterField, string>> = {
  status: "Status",
  label: "Label",
  priority: "Priority",
  milestone: "Milestone",
  repo: "Repository",
};

const ANY: Readonly<Record<FilterField, string>> = {
  status: "Any status",
  label: "Any label",
  priority: "Any priority",
  milestone: "Any milestone",
  repo: "All repositories",
};

const plain = (values: readonly string[]) => values.map((v) => ({ value: v, label: v }));

/** The issue list's filters (status, label, priority, milestone, repository). */
function menuFields(filters: Filters, options: FilterOptions): MenuField[] {
  const chips = filterChips(filters);
  const choices: Readonly<Record<FilterField, { value: string; label: string }[]>> = {
    status: plain(options.statuses),
    label: plain(options.labels),
    priority: [{ value: NO_PRIORITY, label: "No priority" }, ...plain(options.priorities)],
    milestone: [{ value: NO_MILESTONE, label: "No milestone" }, ...plain(options.milestones)],
    repo: plain(options.repos ?? []),
  };
  return FILTER_FIELDS.filter((field) => field !== "repo" || options.repos !== null).map((field) => ({
    id: field,
    label: LABELS[field],
    name: `Filter by ${fieldName(field)}`,
    value: filters[field] ?? null,
    any: ANY[field],
    options: choices[field],
    chip: chips.find((c) => c.field === field)?.text ?? null,
  }));
}

export function IssueFilterMenu({ filters, options, onChange, request }: Props) {
  return (
    <FilterMenu
      fields={menuFields(filters, options)}
      onSet={(id, value) => onChange({ [id]: value })}
      onClear={() => onChange(NO_MENU_FILTERS)}
      request={request}
    />
  );
}

export function IssueFilterChips({ filters, options, onChange }: Omit<Props, "request">) {
  return <FilterChips fields={menuFields(filters, options)} onSet={(id, value) => onChange({ [id]: value })} />;
}
