import { test } from "node:test";
import assert from "node:assert/strict";
import type { LeftOutView, PlanningCopyPlanView, ReasonView } from "../ipc/bindings.ts";
import {
  choicesOf,
  copyLabel,
  doneText,
  initialPicks,
  kindLines,
  pointed,
  rememberUnmatched,
  statusChoices,
  statusLabel,
  stayOut,
  toggled,
  type Unmatched,
} from "./project-copy.ts";

const plan = (extra: Partial<PlanningCopyPlanView> = {}): PlanningCopyPlanView => ({
  project_id: "P",
  project_title: "Roadmap",
  items: 10,
  used: { status: "Status", priority: "Priority", milestone: "Sprint", estimate: "Size" },
  status: 0,
  priority: 0,
  effort: 0,
  milestone: 0,
  issues_changed: 0,
  left_out: [],
  ...extra,
});
const left = (reason: ReasonView, count: number): LeftOutView => ({ reason, count });

test("nothing is turned off at first and no status is pointed", () => {
  assert.deepEqual(choicesOf(initialPicks()), {
    status: true,
    priority: true,
    milestone: true,
    estimate: true,
    status_options: [],
  });
});

test("a kind turned off is sent off and a status pointed is sent with its native name", () => {
  const picks = pointed(toggled(initialPicks(), "priority"), "O_1", "Planned");
  assert.deepEqual(choicesOf(picks), {
    status: true,
    priority: false,
    milestone: true,
    estimate: true,
    status_options: [{ option_id: "O_1", native: "Planned" }],
  });
  assert.equal(toggled(toggled(initialPicks(), "estimate"), "estimate").kinds.estimate, true);
});

test("a status pointed back to Leave out is not sent at all", () => {
  const back = pointed(pointed(initialPicks(), "O_1", "Planned"), "O_1", null);
  assert.deepEqual(choicesOf(back).status_options, []);
});

test("every line names its count and, when the field is named otherwise, the field", () => {
  const lines = kindLines(plan({ status: 4, priority: 3, milestone: 2, effort: 1 }), initialPicks());
  assert.deepEqual(
    lines.map((l) => [l.kind, l.label, l.count, l.from, l.state]),
    [
      ["status", "Status", 4, null, "on"],
      ["priority", "Priority", 3, null, "on"],
      ["milestone", "Milestone", 2, "Sprint", "on"],
      ["estimate", "Estimate", 1, "Size", "on"],
    ],
  );
});

test("a field named like its kind, in any case, is not named again", () => {
  const lines = kindLines(plan({ used: { status: "status", priority: null, milestone: null, estimate: null }, status: 1 }), initialPicks());
  assert.equal(lines[0]?.from, null);
});

test("a kind the Project lacks, or with nothing to copy, is empty", () => {
  const lines = kindLines(plan({ used: { status: "Status", priority: null, milestone: null, estimate: null }, status: 0 }), initialPicks());
  assert.deepEqual(
    lines.map((l) => l.state),
    ["empty", "empty", "empty", "empty"],
  );
});

test("a kind the person turned off keeps its line, and can be turned on again", () => {
  const off = toggled(initialPicks(), "status");
  const lines = kindLines(plan({ status: 0 }), off);
  assert.equal(lines[0]?.state, "off");
  assert.equal(lines[0]?.from, null);
  // The Project lacking the field is still empty, off or not.
  assert.equal(kindLines(plan({ used: { status: null, priority: null, milestone: null, estimate: null } }), off)[0]?.state, "empty");
});

test("the button counts the issues, in the singular too, and says when there is nothing", () => {
  assert.equal(copyLabel(42), "Copy to 42 issues");
  assert.equal(copyLabel(1), "Copy to 1 issue");
  assert.equal(copyLabel(0), "Nothing to copy");
  assert.equal(copyLabel(null), "Copy");
  assert.equal(doneText(42), "Copying to 42 issues. They show in the list right away.");
  assert.equal(doneText(1), "Copying to 1 issue. It shows in the list right away.");
});

test("statuses with no match are the ones the plan leaves out, each with its count", () => {
  const unmatched = rememberUnmatched(
    [],
    plan({
      left_out: [
        left({ kind: "status_unmatched", option_id: "O_1", option: "Blocked" }, 6),
        left({ kind: "status_unmatched", option_id: "O_2", option: "Review" }, 1),
        left({ kind: "archived" }, 3),
      ],
    }),
  );
  assert.deepEqual(unmatched.map(statusLabel), ["“Blocked”, 6 issues", "“Review”, 1 issue"]);
});

test("a status pointed away from the plan stays in the list with the count it had", () => {
  const first: Unmatched[] = [{ id: "O_1", name: "Blocked", count: 6 }];
  const kept = rememberUnmatched(first, plan({ left_out: [] }));
  assert.deepEqual(kept, first);
  const changed = rememberUnmatched(first, plan({ left_out: [left({ kind: "status_unmatched", option_id: "O_1", option: "Blocked" }, 4)] }));
  assert.equal(changed[0]?.count, 4);
});

const status = (name: string, category: "Backlog" | "Planned" | "Started" | "Completed" | "NotPlanned" | "Duplicate" | "Other") => ({ name, category });

test("the select offers the statuses that do not close an issue, once, from every repository", () => {
  const offered = statusChoices([
    { statuses: [status("Backlog", "Backlog"), status("In progress", "Started"), status("Done", "Completed"), status("Won't do", "NotPlanned")] },
    { statuses: [status("backlog", "Backlog"), status("In review", "Started"), status("Todo", "Planned"), status("Duplicate", "Duplicate")] },
  ]);
  assert.deepEqual(offered, ["Backlog", "In progress", "In review", "Todo"]);
  assert.deepEqual(statusChoices([]), []);
});

test("what stays out reads in plain words, one line per reason, biggest first", () => {
  const out = stayOut([
    left({ kind: "not_chosen", repo: "acme/docs" }, 14),
    left({ kind: "already_planned", field: "Status" }, 5),
    left({ kind: "already_planned", field: "Priority" }, 2),
    left({ kind: "issue_closed" }, 9),
    left({ kind: "would_close", option: "Done" }, 3),
    left({ kind: "would_close", option: "Shipped" }, 2),
    left({ kind: "no_milestone", title: "v3", repo: "acme/api" }, 4),
    left({ kind: "priority_unmatched", option_id: "o", option: "Sev1" }, 1),
    left({ kind: "no_priority_field", owner: "acme" }, 6),
    left({ kind: "no_effort_field", owner: "acme" }, 2),
  ]);
  assert.deepEqual(
    out.lines.map((l) => [l.text, l.count]),
    [
      ["Not chosen in Sources: acme/docs", 14],
      ["Closed issues", 9],
      ["Already planned in pard", 7],
      ["No Priority field for acme", 6],
      ["Done in the Project, still open on GitHub", 5],
      ["No milestone “v3” in acme/api", 4],
      ["No Effort field for acme", 2],
      ["Priorities with no match", 1],
    ],
  );
  assert.equal(out.total, 14 + 5 + 2 + 9 + 3 + 2 + 4 + 1 + 6 + 2);
  assert.equal(out.more, 0);
  assert.equal(out.opensSources, true);
});

test("every other reason has its words", () => {
  const out = stayOut([
    left({ kind: "not_an_issue" }, 8),
    left({ kind: "archived" }, 7),
    left({ kind: "number_estimate" }, 6),
    left({ kind: "not_in_cache" }, 5),
    left({ kind: "no_definitions", repo: "acme/api" }, 4),
    left({ kind: "status_unmatched", option_id: "o", option: "Blocked" }, 3),
    left({ kind: "status_skipped", option: "Blocked" }, 2),
    left({ kind: "effort_unmatched", option_id: "o", option: "XXL" }, 1),
  ]);
  assert.deepEqual(
    out.lines.map((l) => l.text),
    [
      "Pull requests and drafts",
      "Archived items",
      "Number estimates are not copied",
      "Issues pard has not read yet",
      "acme/api is not ready to plan yet",
      "Statuses with no match",
      "Statuses you left out",
      "Estimates with no match",
    ],
  );
  assert.equal(out.opensSources, false);
});

test("no more than eight lines show; the rest are counted", () => {
  const many: LeftOutView[] = Array.from({ length: 11 }, (_, i) => left({ kind: "not_chosen", repo: `acme/r${i}` }, 20 - i));
  const out = stayOut(many);
  assert.equal(out.lines.length, 8);
  assert.equal(out.more, 3);
  assert.equal(out.total, many.reduce((n, l) => n + l.count, 0));
  assert.equal(stayOut([]).total, 0);
});
