import { test } from "node:test";
import assert from "node:assert/strict";

import { applyFetched, loadStore, type ActionsRun } from "../store/store.ts";
import type { ActionsJobView_Serialize, WorkflowDispatchSchemaView_Serialize } from "../ipc/bindings.ts";
import {
  commandText,
  describeLogTail,
  dispatchSchemaFor,
  formatElapsed,
  runControls,
  runsForFilter,
  validateDispatchInputs,
} from "./actions.ts";

function run(id: number, fields: Partial<ActionsRun> = {}): ActionsRun {
  return {
    id: String(id),
    node_id: `WFR_${id}`,
    repo: "kuxyy/pard",
    workflow_id: "10",
    workflow_name: "CI",
    name: "CI",
    run_number: id,
    attempt: 1,
    status: "completed",
    conclusion: "success",
    head_sha: "abcdef1234567",
    head_branch: "main",
    event: "push",
    actor_login: "kuxyy",
    actor_avatar_url: "",
    html_url: "",
    created_at: `2026-12-12T10:0${id}:00Z`,
    started_at: `2026-12-12T10:0${id}:00Z`,
    updated_at: `2026-12-12T10:0${id}:30Z`,
    completed_at: null,
    last_transition_at: null,
    last_active_observed_at: null,
    ...fields,
  };
}

function job(conclusion: string | null): ActionsJobView_Serialize {
  return {
    id: "1",
    run_id: "1",
    run_attempt: 1,
    repo: "kuxyy/pard",
    name: "test",
    status: "completed",
    conclusion,
    started_at: null,
    completed_at: null,
    html_url: "",
    steps: [],
  };
}

const SCHEMA: WorkflowDispatchSchemaView_Serialize = {
  repo: "kuxyy/pard",
  workflow_id: "10",
  git_ref: "main",
  dispatchable: true,
  inputs: [
    { name: "target", description: null, required: true, default: null, input_type: "string", options: [] },
    { name: "count", description: null, required: false, default: "1", input_type: "number", options: [] },
    { name: "env", description: null, required: true, default: "staging", input_type: "choice", options: ["staging", "prod"] },
    { name: "dry", description: null, required: false, default: null, input_type: "boolean", options: [] },
  ],
};

test("runs are filtered by repository and workflow, newest first", () => {
  const store = loadStore({
    issues: [],
    project_items: [],
    projects: [],
    comments: [],
    actions_runs: [run(1), run(2, { workflow_id: "11" }), run(3), run(4, { repo: "kuxyy/other" })],
  });
  assert.deepEqual(runsForFilter(store.actionsRuns, "kuxyy/pard", null).map((r) => r.id), ["3", "2", "1"]);
  assert.deepEqual(runsForFilter(store.actionsRuns, "kuxyy/pard", "10").map((r) => r.id), ["3", "1"]);
});

test("a snapshot without Actions lists loads empty ones, and fetched runs patch the store", () => {
  const store = loadStore({ issues: [], project_items: [], projects: [], comments: [] });
  assert.equal(store.actionsRuns.size, 0);
  const patched = applyFetched(store, "ActionsRuns", ["kuxyy/pard:5"], {
    issues: [],
    project_items: [],
    projects: [],
    comments: [],
    actions_runs: [run(5, { status: "in_progress", conclusion: null })],
  });
  assert.equal(patched.actionsRuns.get("kuxyy/pard:5")?.status, "in_progress");
});

test("elapsed time of an active run counts to now, a finished one to its end", () => {
  const now = Date.parse("2026-12-12T10:05:30Z");
  assert.equal(formatElapsed(run(1, { status: "in_progress", conclusion: null }), now), "4m 30s");
  assert.equal(formatElapsed(run(1, { completed_at: "2026-12-12T10:01:42Z" }), now), "42s");
});

test("controls follow the current attempt: re-run when completed, failed-only with failures, cancel while active", () => {
  assert.deepEqual(runControls(run(1), [job("success")]), { canRerunAll: true, canRerunFailed: false, canCancel: false });
  assert.deepEqual(runControls(run(1, { conclusion: "failure" }), []), { canRerunAll: true, canRerunFailed: true, canCancel: false });
  assert.deepEqual(runControls(run(1), [job("failure")]), { canRerunAll: true, canRerunFailed: true, canCancel: false });
  assert.deepEqual(runControls(run(1, { status: "queued", conclusion: null }), []), { canRerunAll: false, canRerunFailed: false, canCancel: true });
});

test("dispatch inputs need the ref and required fields, apply defaults and check types and choices", () => {
  assert.deepEqual(Object.keys(validateDispatchInputs(SCHEMA, "", { target: "x" })), ["__ref"]);
  assert.deepEqual(validateDispatchInputs(SCHEMA, "main", { target: "", env: "" }), {
    target: "Required input 'target' is missing.",
  });
  const wrong = validateDispatchInputs(SCHEMA, "main", { target: "x", count: "many", env: "qa", dry: "maybe" });
  assert.deepEqual(Object.keys(wrong).sort(), ["count", "dry", "env"]);
  assert.deepEqual(validateDispatchInputs(SCHEMA, "main", { target: "x", count: "3", env: "prod", dry: "true" }), {});
  assert.ok(validateDispatchInputs({ ...SCHEMA, dispatchable: false }, "main", {}).__schema);
});

test("an empty log is told apart from a missing one, which offers a retry", () => {
  const empty = describeLogTail({ state: "empty" });
  const missing = describeLogTail({ state: "unavailable", reason: "expired", message: "The log link expired." });
  assert.equal(empty.kind, "empty");
  assert.equal(empty.canRetry, false);
  assert.equal(missing.kind, "unavailable");
  assert.equal(missing.canRetry, true);
  assert.notEqual(empty.heading, missing.heading);
  const step = describeLogTail({
    state: "ready",
    text: "boom",
    scope: { kind: "failed_step", step_name: "Run tests" },
    byte_start: 43717,
    byte_end: 45764,
    total_bytes: 45765,
    truncated: true,
  });
  assert.equal(step.heading, "Failed step: Run tests");
  assert.equal(step.meta, "Showing bytes 43717–45764 of 45765 (truncated)");
  const jobTail = describeLogTail({ state: "ready", text: "x", scope: { kind: "job_tail" }, byte_start: 0, byte_end: 0, total_bytes: 1, truncated: false });
  assert.equal(jobTail.heading, "Job tail");
});

test("command acceptance is worded apart from run state and an unknown outcome is not replayed", () => {
  assert.match(commandText({ kind: "dispatch", state: "accepted", reason: null }), /accepted by GitHub/);
  assert.match(commandText({ kind: "cancel", state: "rejected", reason: "run already completed" }), /refused: run already completed/);
  assert.match(commandText({ kind: "dispatch", state: "unknown", reason: "lost response" }), /not sent again/);
});

test("a dispatch schema counts only for the exact repository, workflow and ref it was read for", () => {
  const { repo, workflow_id: workflowId, git_ref: gitRef } = SCHEMA;
  assert.equal(dispatchSchemaFor(SCHEMA, repo, workflowId, gitRef), SCHEMA);
  assert.equal(dispatchSchemaFor(SCHEMA, repo, workflowId, ` ${gitRef} `), SCHEMA);
  // The field changed: the previous ref's schema is stale at once, before any blur.
  assert.equal(dispatchSchemaFor(SCHEMA, repo, workflowId, `${gitRef}-next`), null);
  assert.equal(dispatchSchemaFor(SCHEMA, repo, workflowId, ""), null);
  assert.equal(dispatchSchemaFor(SCHEMA, repo, "other-workflow", gitRef), null);
  assert.equal(dispatchSchemaFor(SCHEMA, "kuxyy/other", workflowId, gitRef), null);
  assert.equal(dispatchSchemaFor(null, repo, workflowId, gitRef), null);
});
