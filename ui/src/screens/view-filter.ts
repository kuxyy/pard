import type { FieldIterationView, ProjectGithubView } from "../ipc/bindings.ts";
import type { ListIssue } from "./issue-list.ts";

// A GitHub view's `filter` applied to the Project's issues (ADR-0011 decision 9). Pure. What pard
// cannot apply is named to the user instead of failing or being silently dropped.

export interface ViewContext {
  /** The names of the fields that play status, priority and cycle; `null` when none does. */
  statusField: string | null;
  priorityField: string | null;
  cycleField: string | null;
  iterations: readonly FieldIterationView[];
  /** The signed-in user's login, `null` while unknown: what `@me` means. */
  viewer: string | null;
  /** Today as `YYYY-MM-DD`, for `@current`, `@next` and `@previous`. */
  today: string;
}

export interface ViewFilter {
  /** Whether the view shows the issue. */
  matches: (issue: ListIssue) => boolean;
  /** The terms, sorting and grouping pard does not apply, as they are named to the user. */
  unsupported: readonly string[];
  /** The view asks for pull requests only, and pard lists issues: nothing matches. */
  pullRequestsOnly: boolean;
}

type Test = (issue: ListIssue) => boolean;

interface Term {
  /** As written, for the note. */
  raw: string;
  negated: boolean;
  /** `null` for free text. */
  key: string | null;
  values: string[];
}

/** Splits `text` on `separator` (a space: any whitespace), never inside double quotes. */
function split(text: string, separator: " " | ","): string[] {
  const parts: string[] = [];
  let part = "";
  let quoted = false;
  for (const ch of text) {
    if (ch === '"') quoted = !quoted;
    if (!quoted && (separator === " " ? /\s/.test(ch) : ch === separator)) {
      parts.push(part);
      part = "";
    } else {
      part += ch;
    }
  }
  parts.push(part);
  return parts;
}

const unquote = (text: string) => text.replaceAll('"', "");

/** A field or qualifier name as GitHub writes it in a filter: `"Due date"` is `due-date`. */
const fieldKey = (name: string) => unquote(name).trim().toLowerCase().replace(/\s+/g, "-");

const lower = (text: string) => text.trim().toLowerCase();

/** The terms of a filter string: `a b:c,"d e" -f:g`. */
function terms(filter: string): Term[] {
  return split(filter, " ").flatMap((raw): Term[] => {
    const negated = raw.startsWith("-");
    const body = negated ? raw.slice(1) : raw;
    // The first colon outside quotes ends the qualifier's name.
    let colon = -1;
    let quoted = false;
    for (let at = 0; at < body.length && colon === -1; at++) {
      if (body[at] === '"') quoted = !quoted;
      else if (body[at] === ":" && !quoted) colon = at;
    }
    if (colon === -1) {
      const text = unquote(body);
      return text === "" ? [] : [{ raw, negated, key: null, values: [text] }];
    }
    const values = split(body.slice(colon + 1), ",").map(unquote).filter((v) => v !== "");
    return [{ raw, negated, key: fieldKey(body.slice(0, colon)), values }];
  });
}

/** `now`'s day where the user is, as `YYYY-MM-DD`: `ViewContext.today`. */
export function localDay(now: Date = new Date()): string {
  const two = (n: number) => String(n).padStart(2, "0");
  return `${now.getFullYear()}-${two(now.getMonth() + 1)}-${two(now.getDate())}`;
}

/** A day `YYYY-MM-DD` moved by `days`, as text that sorts like a date. */
function addDays(day: string, days: number): string {
  return new Date(Date.parse(`${day}T00:00:00Z`) + days * 86_400_000).toISOString().slice(0, 10);
}

/** The title of the iteration `@current`, `@next` or `@previous` names; `undefined` when none. */
function relativeIteration(value: string, context: ViewContext): string | undefined {
  const sorted = [...context.iterations].sort((a, b) => a.start_date.localeCompare(b.start_date));
  const end = (i: FieldIterationView) => addDays(i.start_date, i.duration);
  switch (lower(value)) {
    case "@current":
      return sorted.find((i) => i.start_date <= context.today && context.today < end(i))?.title;
    case "@next":
      return sorted.find((i) => i.start_date > context.today)?.title;
    case "@previous":
      return sorted.filter((i) => end(i) <= context.today).at(-1)?.title;
    default:
      return undefined;
  }
}

/** A field's value against the wanted ones, ignoring case. */
function among(wanted: readonly string[], read: (issue: ListIssue) => string | null): Test {
  const set = new Set(wanted.map(lower));
  return (issue) => {
    const value = read(issue);
    return value !== null && set.has(lower(value));
  };
}

/** What a term asks of an issue, before negation; `null` when pard does not apply it. */
function testOf(term: Term, context: ViewContext): Test | null {
  const { key, values } = term;
  if (key === null) {
    const text = lower(values[0] ?? "");
    return (i) => i.issue.title.toLowerCase().includes(text);
  }
  // `label:` alone is unfinished, and pard reads no wildcards.
  if (values.length === 0 || values.some((v) => v.includes("*"))) return null;
  const wanted = values.map(lower);
  switch (key) {
    case "is":
      if (!wanted.every((v) => ["open", "closed", "issue", "pr"].includes(v))) return null;
      return (i) =>
        wanted.some((v) => v === "issue" || (v === "open" && i.issue.state === "Open") || (v === "closed" && i.issue.state === "Closed"));
    case "label":
      return (i) => i.issue.labels.some((l) => wanted.includes(lower(l.name)));
    case "assignee": {
      const logins = values.map((v) => (lower(v) === "@me" ? context.viewer : v));
      if (logins.some((v) => v === null || v.startsWith("@"))) return null;
      const set = new Set(logins.map((v) => lower(v ?? "")));
      return (i) => i.issue.assignees.some((a) => set.has(lower(a.login)));
    }
    case "no":
      if (!wanted.every((v) => v === "assignee" || v === "label")) return null;
      return (i) => wanted.some((v) => (v === "assignee" ? i.issue.assignees.length : i.issue.labels.length) === 0);
    case "repo":
      return (i) => wanted.includes(lower(i.issue.repo));
  }
  // pard compares no Project field (`priority:>Low`) and reads no range (`1..3`): read as a
  // value, either would match nothing without a word.
  if (values.some((v) => /[<>]|\.\./.test(v))) return null;
  const named = (field: string | null) => field !== null && fieldKey(field) === key;
  if (context.statusField !== null && (key === "status" || named(context.statusField))) {
    return among(values, (i) => i.status);
  }
  if (named(context.priorityField)) return among(values, (i) => i.priority);
  if (named(context.cycleField)) {
    const titles = values.map((v) => (v.startsWith("@") ? relativeIteration(v, context) : v));
    if (titles.some((t) => t === undefined)) return null;
    return among(titles as string[], (i) => i.cycle);
  }
  return null;
}

/** Whether the term leaves only pull requests. */
function asksForPullRequests(term: Term): boolean {
  if (term.key !== "is" || term.values.length === 0) return false;
  const wanted = term.values.map(lower);
  return term.negated ? wanted.includes("issue") : wanted.every((v) => v === "pr");
}

/** The sorting and grouping of a view that pard does not follow: any but by status. */
function unappliedOrder(view: Pick<ProjectGithubView, "group_by" | "vertical_group_by" | "sort_by">, context: ViewContext): string[] {
  const status = context.statusField === null ? null : fieldKey(context.statusField);
  const other = (name: string) => fieldKey(name) !== status && fieldKey(name) !== "status";
  const grouped = new Set([...view.group_by, ...view.vertical_group_by].filter(other));
  const sorted = new Set(view.sort_by.map((s) => s.field).filter(other));
  return [...[...grouped].map((f) => `group by ${f}`), ...[...sorted].map((f) => `sort by ${f}`)];
}

export function viewFilter(
  view: Pick<ProjectGithubView, "filter" | "group_by" | "vertical_group_by" | "sort_by">,
  context: ViewContext,
): ViewFilter {
  const tests: Test[] = [];
  const unsupported: string[] = [];
  let pullRequestsOnly = false;
  for (const term of terms(view.filter)) {
    const test = testOf(term, context);
    if (test === null) {
      unsupported.push(term.raw);
      continue;
    }
    pullRequestsOnly ||= asksForPullRequests(term);
    tests.push(term.negated ? (i) => !test(i) : test);
  }
  return {
    matches: (issue) => tests.every((test) => test(issue)),
    unsupported: [...unsupported, ...unappliedOrder(view, context)],
    pullRequestsOnly,
  };
}

/** The quiet line above a view's list, or `null` when pard applies all of it. */
export function viewNote(filter: ViewFilter): string | null {
  const lines: string[] = [];
  if (filter.pullRequestsOnly) lines.push("This view asks for pull requests, and pard lists issues here.");
  if (filter.unsupported.length > 0) lines.push(`pard does not apply: ${filter.unsupported.join(", ")}`);
  return lines.length === 0 ? null : lines.join(" ");
}
