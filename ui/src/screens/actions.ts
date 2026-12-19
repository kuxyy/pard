// Pure logic for the Actions screen (milestone 9): filtering, elapsed duration, command
// eligibility, dispatch input validation, and log tail presentation helpers.

import type {
  ActionsCommandStatus,
  ActionsRun,
  ActionsWorkflow,
  PullRequest,
} from "../store/store.ts";
import type {
  ActionsJobView_Serialize,
  LogTailStateView,
  WorkflowDispatchSchemaView_Serialize,
} from "../ipc/bindings.ts";

const ACTIVE_STATUSES = new Set(["queued", "in_progress", "waiting", "requested", "pending"]);
const FAILURE_CONCLUSIONS = new Set(["failure", "timed_out", "startup_failure"]);

export function isRunActive(status: string): boolean {
  return ACTIVE_STATUSES.has(status);
}

export function isFailureConclusion(conclusion: string | null | undefined): boolean {
  return conclusion != null && FAILURE_CONCLUSIONS.has(conclusion);
}

/** Filters workflows for a repository, sorted by name then ID. */
export function workflowsForRepo(
  workflows: ReadonlyMap<string, ActionsWorkflow>,
  repo: string | null,
): ActionsWorkflow[] {
  const list = [...workflows.values()].filter((w) => repo === null || w.repo === repo);
  return list.sort((a, b) => a.name.localeCompare(b.name) || a.id.localeCompare(b.id));
}

/** A run an Inbox alert opens on the Actions screen: its repository, store key and attempt. */
export interface RunFocus {
  repo: string;
  /** `owner/name:run_id`, the key of `Store.actionsRuns`. */
  runKey: string;
  attempt: number;
}

/** Filters runs by repository and optional workflow ID, sorted newest first. */
export function runsForFilter(
  runs: ReadonlyMap<string, ActionsRun>,
  repo: string | null,
  workflowId: string | null,
): ActionsRun[] {
  const list = [...runs.values()].filter(
    (r) => (repo === null || r.repo === repo) && (workflowId === null || r.workflow_id === workflowId),
  );
  return list.sort((a, b) => {
    if (a.created_at !== b.created_at) return a.created_at < b.created_at ? 1 : -1;
    return b.id.localeCompare(a.id);
  });
}

/** The Status filter's choices, in the order the menu lists them. */
export type RunStatusFilter = "in_progress" | "queued" | "success" | "failure" | "cancelled" | "skipped";

export const RUN_STATUS_FILTERS: readonly { value: RunStatusFilter; label: string }[] = [
  { value: "in_progress", label: "In progress" },
  { value: "queued", label: "Queued" },
  { value: "success", label: "Success" },
  { value: "failure", label: "Failure" },
  { value: "cancelled", label: "Cancelled" },
  { value: "skipped", label: "Skipped" },
];

/** Which Status filter choice a run falls under. */
export function runStatusFilter(run: Pick<ActionsRun, "status" | "conclusion">): RunStatusFilter {
  switch (checkTone(run.status, run.conclusion)) {
    case "running":
      return "in_progress";
    case "queued":
      return "queued";
    case "success":
      return "success";
    case "failure":
      return "failure";
    default:
      return run.conclusion === "cancelled" ? "cancelled" : "skipped";
  }
}

/** The run list's filter bar: `null` is "All …". */
export interface RunFilters {
  workflowId: string | null;
  event: string | null;
  status: RunStatusFilter | null;
  branch: string | null;
  actor: string | null;
}

export const NO_RUN_FILTERS: RunFilters = { workflowId: null, event: null, status: null, branch: null, actor: null };

/** How many filters are on: the number the Filter button shows. */
export function activeFilterCount(filters: RunFilters): number {
  return Object.values(filters).filter((v) => v !== null).length;
}

/** The runs every set filter lets through, order kept. */
export function filterRuns(runs: readonly ActionsRun[], filters: RunFilters): ActionsRun[] {
  return runs.filter(
    (r) =>
      (filters.workflowId === null || r.workflow_id === filters.workflowId) &&
      (filters.event === null || r.event === filters.event) &&
      (filters.status === null || runStatusFilter(r) === filters.status) &&
      (filters.branch === null || r.head_branch === filters.branch) &&
      (filters.actor === null || r.actor_login === filters.actor),
  );
}

/** The distinct events, branches and actors of `runs`, sorted: the Event, Branch and Actor menus. */
export interface RunFacets {
  events: string[];
  branches: string[];
  actors: string[];
}

export function runFacets(runs: readonly ActionsRun[]): RunFacets {
  const distinct = (pick: (r: ActionsRun) => string) =>
    [...new Set(runs.map(pick).filter((v) => v !== ""))].sort((a, b) => a.localeCompare(b));
  return {
    events: distinct((r) => r.event),
    branches: distinct((r) => r.head_branch),
    actors: distinct((r) => r.actor_login),
  };
}

const PULL_REQUEST_EVENTS = new Set(["pull_request", "pull_request_target"]);

/**
 * A run row's second line, as GitHub's run list writes it: `lead` is the workflow and run number
 * (`CI #24`), `detail` what started it (`Pull request #38 by kuxyy`, `Commit d5d0fb4 pushed by
 * kuxyy`). A pull request run names the PR of its repository whose head is the run's commit, else
 * whose head branch is the run's branch.
 */
export function runSubtitle(
  run: Pick<ActionsRun, "repo" | "workflow_name" | "run_number" | "id" | "event" | "head_sha" | "head_branch" | "actor_login" | "attempt">,
  pullRequests: Iterable<Pick<PullRequest, "repo" | "number" | "head_oid" | "head_ref_name">>,
): { lead: string; detail: string } {
  const lead = `${run.workflow_name} #${run.run_number ?? run.id}`;
  let detail: string;
  if (PULL_REQUEST_EVENTS.has(run.event)) {
    const same = [...pullRequests].filter((p) => p.repo === run.repo);
    const pr = same.find((p) => p.head_oid === run.head_sha) ?? same.find((p) => p.head_ref_name === run.head_branch);
    detail = pr ? `Pull request #${pr.number} by ${run.actor_login}` : `Pull request by ${run.actor_login}`;
  } else if (run.event === "push") {
    detail = `Commit ${run.head_sha.slice(0, 7)} pushed by ${run.actor_login}`;
  } else if (run.event === "workflow_dispatch") {
    detail = `Manually run by ${run.actor_login}`;
  } else if (run.event === "schedule") {
    detail = "Scheduled";
  } else {
    const words = run.event.replace(/_/g, " ");
    detail = `${words.charAt(0).toUpperCase()}${words.slice(1)} by ${run.actor_login}`;
  }
  if (run.attempt > 1) detail += `, attempt ${run.attempt}`;
  return { lead, detail };
}

/** The job a run opens on: its first failed job, else its first job. */
export function defaultJobId(jobs: readonly Pick<ActionsJobView_Serialize, "id" | "conclusion">[]): string | null {
  return (jobs.find((j) => isFailureConclusion(j.conclusion)) ?? jobs[0])?.id ?? null;
}

/** Returns recent commands for a repository or run, newest first. */
export function commandsForTarget(
  commands: ReadonlyMap<string, ActionsCommandStatus>,
  repo: string | null,
  workflowId: string | null,
  runId: string | null,
): ActionsCommandStatus[] {
  const list = [...commands.values()].filter((c) => {
    if (repo !== null && c.repo !== repo) return false;
    if (runId !== null && c.run_id === runId) return true;
    if (workflowId !== null && c.workflow_id === workflowId) return true;
    return runId === null && workflowId === null;
  });
  return list.sort((a, b) => (b.updated_at ?? 0) - (a.updated_at ?? 0));
}

/** Computes elapsed duration from `started_at`/`created_at` to `nowMs` (active) or `completed_at`/`updated_at`. */
export function formatElapsed(run: Pick<ActionsRun, "status" | "created_at" | "started_at" | "completed_at" | "updated_at">, nowMs: number): string {
  const startMs = Date.parse(run.started_at ?? run.created_at);
  if (Number.isNaN(startMs)) return "—";
  const endMs = isRunActive(run.status)
    ? nowMs
    : Date.parse(run.completed_at ?? run.updated_at);
  if (Number.isNaN(endMs)) return "—";
  const secs = Math.max(0, Math.floor((endMs - startMs) / 1000));
  const mins = Math.floor(secs / 60);
  const remSecs = secs % 60;
  if (mins >= 60) {
    const hrs = Math.floor(mins / 60);
    const remMins = mins % 60;
    return `${hrs}h ${remMins}m`;
  }
  if (mins > 0) return `${mins}m ${remSecs}s`;
  return `${secs}s`;
}

/** Visual tone token key for a run/job/step status + conclusion. */
export type CheckTone = "success" | "failure" | "running" | "queued" | "skipped";

export function checkTone(status: string, conclusion: string | null | undefined): CheckTone {
  if (status === "queued" || status === "waiting" || status === "requested" || status === "pending") {
    return "queued";
  }
  if (status === "in_progress") return "running";
  if (conclusion === "success") return "success";
  if (isFailureConclusion(conclusion)) return "failure";
  return "skipped";
}

/** A run, job or step state in words, for the reader behind its icon (`failure`, `in progress`). */
export function statusLabel(status: string, conclusion: string | null | undefined): string {
  return status === "completed" ? (conclusion ?? "completed") : status.replace(/_/g, " ");
}

/** Eligibility for re-run all, re-run failed jobs, and cancel commands. */
export interface RunControls {
  canRerunAll: boolean;
  canRerunFailed: boolean;
  canCancel: boolean;
}

export function runControls(
  run: ActionsRun | null,
  jobs: readonly ActionsJobView_Serialize[],
): RunControls {
  if (!run) return { canRerunAll: false, canRerunFailed: false, canCancel: false };
  const active = isRunActive(run.status);
  const completed = run.status === "completed";
  const hasFailures =
    isFailureConclusion(run.conclusion) ||
    jobs.some((j) => isFailureConclusion(j.conclusion));
  return {
    canRerunAll: completed,
    canRerunFailed: completed && hasFailures,
    canCancel: active,
  };
}

/** What a bulk command does to the selected runs. */
export type BulkRunCommand = "rerun-failed" | "cancel";

/**
 * The selected runs a bulk command applies to, in list order: those `runControls` allows it on.
 * `skipped` counts the others, so the screen can say how many it left alone.
 */
export function bulkRunPlan(
  runs: readonly ActionsRun[],
  command: BulkRunCommand,
): { eligible: ActionsRun[]; skipped: number } {
  const eligible = runs.filter((r) => {
    const controls = runControls(r, []);
    return command === "cancel" ? controls.canCancel : controls.canRerunFailed;
  });
  return { eligible, skipped: runs.length - eligible.length };
}

/** Builds initial input values from a resolved dispatch schema's defaults. */
export function initialDispatchInputs(
  schema: WorkflowDispatchSchemaView_Serialize | null,
): Record<string, string> {
  const out: Record<string, string> = {};
  if (!schema) return out;
  for (const spec of schema.inputs) {
    out[spec.name] = spec.default ?? "";
  }
  return out;
}

/** The exact selection a dispatch schema answers: repository, workflow and ref, trimmed. */
export function dispatchSchemaKey(repo: string, workflowId: string, gitRef: string): string {
  return `${repo}\u0000${workflowId}\u0000${gitRef.trim()}`;
}

/**
 * The schema when it was read for exactly this repository, workflow and ref, else `null`: a schema
 * of another ref (the one before the field changed) never validates or sends inputs.
 */
export function dispatchSchemaFor(
  schema: WorkflowDispatchSchemaView_Serialize | null,
  repo: string,
  workflowId: string,
  gitRef: string,
): WorkflowDispatchSchemaView_Serialize | null {
  if (schema === null || gitRef.trim() === "") return null;
  return dispatchSchemaKey(schema.repo, schema.workflow_id, schema.git_ref) === dispatchSchemaKey(repo, workflowId, gitRef)
    ? schema
    : null;
}

/** Validates dispatch inputs against the resolved schema before sending to IPC. */
export function validateDispatchInputs(
  schema: WorkflowDispatchSchemaView_Serialize | null,
  gitRef: string,
  values: Readonly<Record<string, string>>,
): Record<string, string> {
  const errors: Record<string, string> = {};
  if (!gitRef.trim()) {
    errors.__ref = "Git ref is required.";
  }
  if (!schema) {
    errors.__schema = "Dispatch schema is not loaded yet.";
    return errors;
  }
  if (!schema.dispatchable) {
    errors.__schema = `Workflow is not dispatchable on '${gitRef}'.`;
    return errors;
  }
  for (const spec of schema.inputs) {
    const raw = (values[spec.name] ?? "").trim();
    const effective = raw || (spec.default ?? "");
    if (!effective) {
      if (spec.required) errors[spec.name] = `Required input '${spec.name}' is missing.`;
      continue;
    }
    if (spec.input_type === "boolean") {
      const lower = effective.toLowerCase();
      if (lower !== "true" && lower !== "false") {
        errors[spec.name] = "Must be 'true' or 'false'.";
      }
    } else if (spec.input_type === "number") {
      const num = Number(effective);
      if (!Number.isFinite(num)) {
        errors[spec.name] = "Must be a valid number.";
      }
    } else if (spec.input_type === "choice") {
      if (!spec.options.includes(effective)) {
        errors[spec.name] = `Must be one of: ${spec.options.join(", ")}.`;
      }
    }
  }
  return errors;
}

/** Human-readable presentation of a log tail state, clearly distinguishing empty from unavailable. */
export interface LogTailDisplay {
  kind: "idle" | "loading" | "empty" | "ready" | "unavailable";
  heading: string;
  meta: string | null;
  text: string | null;
  canRetry: boolean;
}

export function describeLogTail(tail: LogTailStateView | null): LogTailDisplay {
  if (!tail) {
    return {
      kind: "idle",
      heading: "Select a job or failed step to load its bounded log tail",
      meta: null,
      text: null,
      canRetry: false,
    };
  }
  switch (tail.state) {
    case "loading":
      return {
        kind: "loading",
        heading: "Loading bounded log tail…",
        meta: null,
        text: null,
        canRetry: false,
      };
    case "empty":
      return {
        kind: "empty",
        heading: "Log is empty (0 bytes)",
        meta: "0 bytes returned by storage",
        text: null,
        canRetry: false,
      };
    case "ready": {
      const heading =
        tail.scope.kind === "failed_step"
          ? `Failed step: ${tail.scope.step_name}`
          : "Job tail";
      const start = tail.byte_start ?? 0;
      const end = tail.byte_end ?? 0;
      const total = tail.total_bytes ?? 0;
      const meta = tail.truncated
        ? `Showing bytes ${start}–${end} of ${total} (truncated)`
        : `Showing all ${total} bytes`;
      return {
        kind: "ready",
        heading,
        meta,
        text: tail.text,
        canRetry: false,
      };
    }
    case "unavailable":
      return {
        kind: "unavailable",
        heading: "Log tail unavailable",
        meta: tail.message,
        text: null,
        canRetry: true,
      };
  }
}

/** Moves an index within `[0, length - 1]`. */
export function moveIndex(current: number, delta: -1 | 1, length: number): number {
  if (length <= 0) return -1;
  if (current < 0) return 0;
  return Math.max(0, Math.min(length - 1, current + delta));
}

const COMMAND_NAMES: Readonly<Record<string, string>> = {
  dispatch: "Workflow run request",
  rerun_all: "Re-run of all jobs",
  rerun_failed_jobs: "Re-run of failed jobs",
  cancel: "Cancellation",
};

/**
 * What a command's acceptance says, kept apart from the run's own state: an accepted command
 * only means GitHub took the request; the next sync shows the run and its conclusion.
 */
export function commandText(command: Pick<ActionsCommandStatus, "kind" | "state" | "reason">): string {
  const name = COMMAND_NAMES[command.kind] ?? "Command";
  switch (command.state) {
    case "pending":
      return `${name} is waiting to be sent.`;
    case "accepted":
      return `${name} accepted by GitHub. The run updates on the next sync.`;
    case "rejected":
      return `${name} refused: ${command.reason ?? "no reason given"}.`;
    default:
      return `${name} outcome is unknown: ${command.reason ?? "no answer from GitHub"}. It is not sent again automatically.`;
  }
}
