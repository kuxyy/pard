import assert from "node:assert/strict";
import { test } from "node:test";
import type { ProjectGithubView } from "../ipc/bindings.ts";
import { NO_PLANNING } from "../store/store.ts";
import type { ListIssue } from "./issue-list.ts";
import { localDay, viewFilter, viewNote, type ViewContext } from "./view-filter.ts";

const CONTEXT: ViewContext = {
  statusField: "Stage",
  priorityField: "Prioridade",
  cycleField: "Sprint cycle",
  iterations: [
    { id: "a", title: "Cycle 1", start_date: "2026-12-01", duration: 7 },
    { id: "b", title: "Cycle 2", start_date: "2026-12-08", duration: 7 },
    { id: "c", title: "Cycle 3", start_date: "2026-12-15", duration: 7 },
  ],
  viewer: "kuxyy",
  today: "2026-12-10",
};

function issue(
  number: number,
  over: {
    title?: string;
    state?: "Open" | "Closed";
    repo?: string;
    labels?: string[];
    assignees?: string[];
    status?: string;
    priority?: string;
    cycle?: string;
  } = {},
): ListIssue {
  return {
    issue: {
      node_id: `I_${number}`,
      repo: over.repo ?? "kuxyy/pard",
      number,
      title: over.title ?? `Issue ${number}`,
      body: "",
      state: over.state ?? "Open",
      labels: (over.labels ?? []).map((name) => ({ name, color: "000000" })),
      assignees: (over.assignees ?? []).map((login) => ({ login, avatar_url: "" })),
      updated_at: "",
      sub_issues: [],
      blocked_by: [],
      planning: NO_PLANNING,
      write: null,
    },
    key: `${over.repo ?? "kuxyy/pard"}#${number}`,
    status: over.status ?? null,
    priority: over.priority ?? null,
    cycle: over.cycle ?? null,
    level: "none",
    write: null,
    projectId: null,
    projectTitle: null,
    projectIds: [],
  };
}

const ISSUES = [
  issue(1, { title: "Fix the sync loop", labels: ["bug"], assignees: ["kuxyy"], status: "In progress", priority: "Alta", cycle: "Cycle 2" }),
  issue(2, { title: "Sync docs", state: "Closed", labels: ["docs"], assignees: ["octocat"], status: "Done", cycle: "Cycle 1" }),
  issue(3, { title: "Publish the site", repo: "kuxyy/site", labels: ["good first issue"], status: "Todo", priority: "Baixa", cycle: "Cycle 3" }),
  issue(4, { title: "Loose end" }),
];

const view = (filter: string, over: Partial<ProjectGithubView> = {}) =>
  ({ filter, group_by: [], vertical_group_by: [], sort_by: [], ...over });

function shown(filter: string, context: ViewContext = CONTEXT): number[] {
  const made = viewFilter(view(filter), context);
  assert.deepEqual(made.unsupported, [], filter);
  return ISSUES.filter(made.matches).map((i) => i.issue.number);
}

test("an empty filter shows everything", () => {
  assert.deepEqual(shown("  "), [1, 2, 3, 4]);
});

test("free text matches the title, every word, and quotes keep a phrase together", () => {
  assert.deepEqual(shown("sync"), [1, 2]);
  assert.deepEqual(shown("loop sync"), [1]);
  assert.deepEqual(shown('"the sync"'), [1]);
  assert.deepEqual(shown('"sync the"'), []);
  assert.deepEqual(shown("-sync"), [3, 4]);
});

test("is:open, is:closed and is:issue", () => {
  assert.deepEqual(shown("is:open"), [1, 3, 4]);
  assert.deepEqual(shown("is:closed"), [2]);
  assert.deepEqual(shown("is:issue"), [1, 2, 3, 4]);
  assert.deepEqual(shown("is:open,closed"), [1, 2, 3, 4]);
  assert.deepEqual(shown("is:issue is:open"), [1, 3, 4]);
});

test("is:pr alone shows nothing and says why", () => {
  const made = viewFilter(view("is:pr"), CONTEXT);
  assert.deepEqual(ISSUES.filter(made.matches), []);
  assert.equal(made.pullRequestsOnly, true);
  assert.match(viewNote(made) ?? "", /pull requests/);
  assert.equal(viewFilter(view("is:issue,pr"), CONTEXT).pullRequestsOnly, false);
  assert.equal(viewFilter(view("-is:issue"), CONTEXT).pullRequestsOnly, true);
});

test("labels: a comma list is OR, two terms are AND, quotes keep spaces, `-` excludes", () => {
  assert.deepEqual(shown("label:bug,docs"), [1, 2]);
  assert.deepEqual(shown("label:BUG label:docs"), []);
  assert.deepEqual(shown('label:"good first issue"'), [3]);
  assert.deepEqual(shown('label:"good first issue",bug'), [1, 3]);
  assert.deepEqual(shown("-label:bug"), [2, 3, 4]);
  assert.deepEqual(shown("-label:bug,docs"), [3, 4]);
});

test("assignee, @me and no:", () => {
  assert.deepEqual(shown("assignee:Octocat"), [2]);
  assert.deepEqual(shown("assignee:@me"), [1]);
  assert.deepEqual(shown("assignee:@me,octocat"), [1, 2]);
  assert.deepEqual(shown("-assignee:@me"), [2, 3, 4]);
  assert.deepEqual(shown("no:assignee"), [3, 4]);
  assert.deepEqual(shown("no:label"), [4]);
  assert.deepEqual(shown("-no:label"), [1, 2, 3]);
});

test("@me without a signed-in user is reported, not applied", () => {
  const made = viewFilter(view("assignee:@me"), { ...CONTEXT, viewer: null });
  assert.deepEqual(made.unsupported, ["assignee:@me"]);
  assert.equal(ISSUES.filter(made.matches).length, ISSUES.length);
});

test("repo:owner/name", () => {
  assert.deepEqual(shown("repo:kuxyy/site"), [3]);
  assert.deepEqual(shown("-repo:kuxyy/site"), [1, 2, 4]);
});

test("the status field by `status` or its mapped name", () => {
  assert.deepEqual(shown('status:"In progress"'), [1]);
  assert.deepEqual(shown('stage:"in progress",Todo'), [1, 3]);
  assert.deepEqual(shown("-status:Done"), [1, 3, 4]);
});

test("the mapped priority field, by its own name only", () => {
  assert.deepEqual(shown("prioridade:Alta,Baixa"), [1, 3]);
  assert.deepEqual(viewFilter(view("priority:Alta"), CONTEXT).unsupported, ["priority:Alta"]);
});

test("the cycle field: a title, @current, @next and @previous; a spaced name is hyphenated", () => {
  assert.deepEqual(shown("sprint-cycle:@current"), [1]);
  assert.deepEqual(shown("sprint-cycle:@next"), [3]);
  assert.deepEqual(shown("sprint-cycle:@previous"), [2]);
  assert.deepEqual(shown('"Sprint cycle":"Cycle 1",@next'), [2, 3]);
});

test("an iteration that does not exist is reported", () => {
  const made = viewFilter(view("sprint-cycle:@current"), { ...CONTEXT, today: "2027-06-01" });
  assert.deepEqual(made.unsupported, ["sprint-cycle:@current"]);
});

test("unknown qualifiers and values are reported and leave the rest applied", () => {
  const made = viewFilter(view("reviewer:octocat is:merged label: label:*ug is:open -updated:>2026-01-01"), CONTEXT);
  assert.deepEqual(made.unsupported, ["reviewer:octocat", "is:merged", "label:", "label:*ug", "-updated:>2026-01-01"]);
  assert.deepEqual(ISSUES.filter(made.matches).map((i) => i.issue.number), [1, 3, 4]);
  assert.match(viewNote(made) ?? "", /^pard does not apply: reviewer:octocat, is:merged/);
});

test("sorting and grouping other than by status are reported", () => {
  const made = viewFilter(
    view("", {
      group_by: ["Stage", "Assignees"],
      vertical_group_by: ["Status"],
      sort_by: [{ field: "stage", descending: false }, { field: "Title", descending: true }],
    }),
    CONTEXT,
  );
  assert.deepEqual(made.unsupported, ["group by Assignees", "sort by Title"]);
  assert.equal(viewNote(viewFilter(view("is:open"), CONTEXT)), null);
});

test("comparisons and ranges on a field are reported, not matched as a value", () => {
  for (const term of [
    "sprint-cycle:>@current",
    "prioridade:>Low",
    "prioridade:<=Alta",
    'sprint-cycle:"Sprint 1".."Sprint 3"',
    "stage:1..3",
  ]) {
    const made = viewFilter(view(term), CONTEXT);
    assert.deepEqual(made.unsupported, [term], term);
    assert.equal(ISSUES.filter(made.matches).length, ISSUES.length, term);
    assert.equal(viewNote(made), `pard does not apply: ${term}`);
  }
});

test("today is the user's local day", () => {
  assert.equal(localDay(new Date(2026, 0, 5, 23, 59)), "2026-01-05");
  assert.equal(localDay(new Date(2026, 0, 6, 0, 0)), "2026-01-06");
});
