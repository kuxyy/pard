// The Actions screen (milestone 9): workflows and recent runs per repository, run detail with
// jobs, steps and the bounded tail of a failed step's log, and the run controls (re-run, cancel,
// workflow_dispatch). Network work happens only in the engine's `advance`: this screen registers
// demand and reads what the engine holds again after each sync.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import {
  commands,
  type ActionsRunDetailView_Serialize,
  type DispatchSchemaResultView_Serialize,
  type SourcesView,
  type SyncStatus,
  type WorkflowInputSpecView_Serialize,
} from "../ipc/bindings.ts";
import { problemText } from "../ipc/use-event.ts";
import type { ActionsRun, ActionsWorkflow, Store } from "../store/store.ts";
import { isTyping } from "../shortcuts/go.ts";
import { EmptyState } from "./EmptyState.tsx";
import {
  checkTone,
  commandsForTarget,
  describeLogTail,
  dispatchSchemaFor,
  dispatchSchemaKey,
  formatElapsed,
  initialDispatchInputs,
  isFailureConclusion,
  isRunActive,
  moveIndex,
  runControls,
  runsForFilter,
  validateDispatchInputs,
  workflowsForRepo,
  commandText,
  type RunFocus,
} from "./actions.ts";
import { Tooltip } from "./Tooltip.tsx";
import "./Actions.css";
import { useHints } from "../shortcuts/Keys.tsx";
import { hint } from "../shortcuts/hint-store.ts";
import { chips, keyText, pressed } from "../shortcuts/registry.ts";

/** How long typing in the ref field pauses before its dispatch schema is asked for. */
const REF_ASK_MS = 400;

interface Props {
  sources: SourcesView;
  store: Store;
  /** The last sync's status: a new one means `advance` ended, so the detail is read again. */
  lastSync: SyncStatus | null;
  /** A run to open at an attempt (an Inbox alert); a new object each time it is opened. */
  focus?: RunFocus | null;
  onBack: () => void;
}

type Pane = "workflows" | "runs" | "detail";

export function Actions({ sources, store, lastSync, focus = null, onBack }: Props) {
  const [repo, setRepo] = useState<string | null>(sources.repos[0] ?? null);
  const workflows = useMemo(() => workflowsForRepo(store.actionsWorkflows, repo), [store.actionsWorkflows, repo]);
  // Index 0 is "All workflows"; the rest follow `workflows`.
  const [workflowIndex, setWorkflowIndex] = useState(0);
  const [workflowId, setWorkflowId] = useState<string | null>(null);
  const runs = useMemo(() => runsForFilter(store.actionsRuns, repo, workflowId), [store.actionsRuns, repo, workflowId]);
  const [runIndex, setRunIndex] = useState(0);
  const [openRunKey, setOpenRunKey] = useState<string | null>(null);
  const [dispatching, setDispatching] = useState<ActionsWorkflow | null>(null);
  // An Inbox alert's run: its repository, all workflows, the run open at the alert's attempt.
  const [focusSeen, setFocusSeen] = useState<RunFocus | null>(null);
  if (focus !== null && focus !== focusSeen) {
    setFocusSeen(focus);
    setRepo(focus.repo);
    setWorkflowIndex(0);
    setWorkflowId(null);
    setOpenRunKey(focus.runKey);
    const index = runsForFilter(store.actionsRuns, focus.repo, null).findIndex((r) => `${r.repo}:${r.id}` === focus.runKey);
    setRunIndex(Math.max(index, 0));
  }

  const workflowList = useRef<HTMLUListElement>(null);
  const runList = useRef<HTMLUListElement>(null);
  const detailPane = useRef<HTMLElement>(null);
  const focusPane = useCallback((pane: Pane) => {
    const target = pane === "workflows" ? workflowList.current : pane === "runs" ? runList.current : detailPane.current;
    target?.focus();
  }, []);

  useLayoutEffect(() => {
    workflowList.current?.focus();
  }, []);

  // The run an alert opened has the keys in the detail; later the focus follows the keys.
  useLayoutEffect(() => {
    if (focusSeen !== null) focusPane("detail");
  }, [focusSeen, focusPane]);

  // Keyboard moves don't scroll an aria-activedescendant list by themselves: keep the active row in view.
  useEffect(() => {
    workflowList.current?.querySelector(`#workflow-${workflowIndex}`)?.scrollIntoView({ block: "nearest" });
  }, [workflowIndex, workflows]);
  const activeRunId = runs[runIndex]?.id;
  useEffect(() => {
    if (activeRunId !== undefined) runList.current?.querySelector(`#run-${activeRunId}`)?.scrollIntoView({ block: "nearest" });
  }, [activeRunId]);

  const now = useNow(runs.some((r) => isRunActive(r.status)));
  const openRun = openRunKey === null ? null : (store.actionsRuns.get(openRunKey) ?? null);

  const chooseWorkflow = (index: number) => {
    const chosen = index === 0 ? null : (workflows[index - 1] ?? null);
    setWorkflowId(chosen?.id ?? null);
    setRunIndex(0);
    focusPane("runs");
  };

  const onWorkflowKey = (event: KeyboardEvent<HTMLUListElement>) => {
    if (isTyping(event.target)) return;
    const count = workflows.length + 1;
    if (pressed(event, "row.down")) {
      event.preventDefault();
      setWorkflowIndex((i) => moveIndex(i, 1, count));
    } else if (pressed(event, "row.up")) {
      event.preventDefault();
      setWorkflowIndex((i) => moveIndex(i, -1, count));
    } else if (pressed(event, "actions.open")) {
      event.preventDefault();
      chooseWorkflow(workflowIndex);
    } else if (pressed(event, "actions.dispatch")) {
      const workflow = workflows[workflowIndex - 1];
      if (workflow?.dispatchable) {
        event.preventDefault();
        setDispatching(workflow);
      }
    } else if (pressed(event, "row.back")) {
      event.preventDefault();
      onBack();
    }
  };

  const onRunKey = (event: KeyboardEvent<HTMLUListElement>) => {
    if (isTyping(event.target)) return;
    if (pressed(event, "row.down")) {
      event.preventDefault();
      setRunIndex((i) => moveIndex(i, 1, runs.length));
    } else if (pressed(event, "row.up")) {
      event.preventDefault();
      setRunIndex((i) => moveIndex(i, -1, runs.length));
    } else if (pressed(event, "actions.open")) {
      const run = runs[runIndex];
      if (run) {
        event.preventDefault();
        setOpenRunKey(`${run.repo}:${run.id}`);
        focusPane("detail");
      }
    } else if (pressed(event, "actions.paneBack")) {
      event.preventDefault();
      focusPane("workflows");
    }
  };

  useHints("page", [hint("move", "row.down", "row.up"), hint("open", "row.open"), hint("back", "row.back")]);

  const repoCommands = commandsForTarget(store.actionsCommands, repo, null, null).filter((c) => c.kind === "dispatch");

  return (
    <section className="actions-screen" aria-label="Actions">
      <header className="actions-header">
        <div className="actions-header-left">
          <h1 className="actions-title">Actions</h1>
          <label className="actions-field">
            <span className="secondary">Repository</span>
            <select
              aria-label="Repository"
              value={repo ?? ""}
              onChange={(e) => {
                setRepo(e.target.value || null);
                setWorkflowIndex(0);
                setWorkflowId(null);
                setRunIndex(0);
                setOpenRunKey(null);
              }}
            >
              {sources.repos.map((r) => (
                <option key={r} value={r}>{r}</option>
              ))}
            </select>
          </label>
        </div>
        <div className="actions-header-right">
        </div>
      </header>

      {repoCommands.slice(0, 1).map((c) => (
        <CommandBanner key={c.action_id} state={c.state} text={commandText(c)} />
      ))}

      {dispatching && repo && (
        <DispatchForm
          repo={repo}
          workflow={dispatching}
          suggestedRef={runs.find((r) => r.workflow_id === dispatching.id)?.head_branch ?? "main"}
          lastSync={lastSync}
          onClose={() => {
            setDispatching(null);
            focusPane("workflows");
          }}
        />
      )}

      <div className="actions-layout">
        <section className="actions-pane actions-list-pane" aria-label="Workflows pane">
          <h2 className="actions-pane-title">Workflows</h2>
          <ul
            ref={workflowList}
            className="actions-list"
            role="listbox"
            aria-label="Workflows"
            tabIndex={0}
            aria-activedescendant={`workflow-${workflowIndex}`}
            onKeyDown={onWorkflowKey}
          >
            {[null, ...workflows].map((w, index) => {
              const chosen = (w?.id ?? null) === workflowId;
              return (
                <li
                  key={w?.id ?? "all"}
                  id={`workflow-${index}`}
                  role="option"
                  aria-selected={chosen}
                  className={`actions-row${index === workflowIndex ? " selected" : ""}`}
                  onClick={() => {
                    setWorkflowIndex(index);
                    chooseWorkflow(index);
                  }}
                >
                  <span>{w?.name ?? "All workflows"}</span>
                  {w?.dispatchable && <Tooltip label={`Press ${keyText("actions.dispatch")} to run`}>
                    {(trigger) => (
                      <span className="actions-badge" {...trigger}>Manual</span>
                    )}
                  </Tooltip>}
                </li>
              );
            })}
          </ul>
          {workflows[workflowIndex - 1]?.dispatchable && (
            <Tooltip label="Run workflow" keys={chips("actions.dispatch")}>
              {(trigger) => (
                <button type="button" className="button secondary" onClick={() => setDispatching(workflows[workflowIndex - 1] ?? null)} {...trigger}>
                  Run workflow
                </button>
              )}
            </Tooltip>
          )}
        </section>

        <section className="actions-pane actions-list-pane" aria-label="Runs pane">
          <h2 className="actions-pane-title">Runs</h2>
          {runs.length === 0 ? (
            <EmptyState title="No runs yet" text="Runs of this repository appear here after the next sync." />
          ) : (
            <ul
              ref={runList}
              className="actions-list"
              role="listbox"
              aria-label="Runs"
              tabIndex={0}
              aria-activedescendant={runs[runIndex] ? `run-${runs[runIndex].id}` : undefined}
              onKeyDown={onRunKey}
            >
              {runs.map((run, index) => (
                <RunRow
                  key={run.id}
                  run={run}
                  now={now}
                  active={index === runIndex}
                  open={openRunKey === `${run.repo}:${run.id}`}
                  onOpen={() => {
                    setRunIndex(index);
                    setOpenRunKey(`${run.repo}:${run.id}`);
                  }}
                />
              ))}
            </ul>
          )}
        </section>

        <section
          ref={detailPane}
          className="actions-pane"
          aria-label="Run detail"
          tabIndex={-1}
          onKeyDown={(e) => {
            if (isTyping(e.target)) return;
            if (pressed(e, "row.back")) {
              e.preventDefault();
              focusPane("runs");
            }
          }}
        >
          {openRun ? (
            <RunDetail
              key={`${openRunKey}@${focusSeen?.runKey === openRunKey ? focusSeen.attempt : "latest"}`}
              run={openRun}
              store={store}
              lastSync={lastSync}
              now={now}
              initialAttempt={focusSeen?.runKey === openRunKey ? focusSeen.attempt : undefined}
            />
          ) : (
            <EmptyState title="No run open" text={`Choose a run and press ${keyText("row.open")} to see its jobs.`} />
          )}
        </section>
      </div>
    </section>
  );
}

/** The current time, ticking each second while `ticking`, for the elapsed time of active runs. */
function useNow(ticking: boolean): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!ticking) return;
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [ticking]);
  return now;
}

function StatusBadge({ status, conclusion }: { status: string; conclusion: string | null | undefined }) {
  const tone = checkTone(status, conclusion);
  const label = status === "completed" ? (conclusion ?? "completed") : status.replace("_", " ");
  return <span className={`actions-badge tone-${tone}`}>{label}</span>;
}

function RunRow({ run, now, active, open, onOpen }: {
  run: ActionsRun;
  now: number;
  active: boolean;
  open: boolean;
  onOpen: () => void;
}) {
  return (
    <li
      id={`run-${run.id}`}
      role="option"
      aria-selected={open}
      className={`actions-row${active ? " selected" : ""}`}
      onClick={onOpen}
    >
      <span className="actions-run-text">
        <span className="actions-run-title">{run.name || run.workflow_name}</span>
        <span className="actions-run-meta">
          {run.name && run.name !== run.workflow_name && <span>{run.workflow_name}</span>}
          <Tooltip label={run.head_branch} truncated>
            {(trigger) => (
              <span className="mono actions-branch" {...trigger}>{run.head_branch}</span>
            )}
          </Tooltip>
          <span>{run.actor_login}</span>
          {run.attempt > 1 && <span>attempt {run.attempt}</span>}
          <span className="mono">{formatElapsed(run, now)}</span>
        </span>
      </span>
      <StatusBadge status={run.status} conclusion={run.conclusion} />
    </li>
  );
}

function CommandBanner({ state, text }: { state: string; text: string }) {
  return (
    <div className={`actions-command-banner state-${state}`} role="status" aria-label="Command">
      {text}
    </div>
  );
}

/** Reads the run's detail again after each sync, discarding answers for an older request. */
function useRunDetail(repo: string, runId: string, attempt: number, logJobId: string | null, lastSync: SyncStatus | null, runUpdated: string) {
  const [detail, setDetail] = useState<ActionsRunDetailView_Serialize | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [reload, setReload] = useState(0);
  const revision = useRef(0);
  useEffect(() => {
    const mine = ++revision.current;
    commands.actionsRunDetail(repo, runId, attempt, logJobId).then(
      (d) => {
        if (revision.current === mine) {
          setDetail(d);
          setProblem(null);
        }
      },
      (e: unknown) => {
        if (revision.current === mine) setProblem(problemText(e));
      },
    );
  }, [repo, runId, attempt, logJobId, lastSync, runUpdated, reload]);
  return { detail, problem, reread: () => setReload((n) => n + 1) };
}

function RunDetail({
  run,
  store,
  lastSync,
  now,
  initialAttempt,
}: {
  run: ActionsRun;
  store: Store;
  lastSync: SyncStatus | null;
  now: number;
  /** The attempt an Inbox alert named; the latest one otherwise. */
  initialAttempt?: number;
}) {
  const [attempt, setAttempt] = useState(initialAttempt ?? run.attempt);
  // A newer attempt replaces the summary: follow it unless the user (or an alert) chose an older one.
  const followLatest = useRef(initialAttempt === undefined || initialAttempt === run.attempt);
  useEffect(() => {
    if (followLatest.current) setAttempt(run.attempt);
  }, [run.attempt]);
  const [logJobId, setLogJobId] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    commands.actionsRequestRunDetail(run.repo, run.id, attempt).catch((e: unknown) => setProblem(problemText(e)));
  }, [run.repo, run.id, attempt, run.updated_at]);

  const { detail, problem: readProblem, reread } = useRunDetail(run.repo, run.id, attempt, logJobId, lastSync, run.updated_at);
  const jobs = detail?.attempt === attempt ? detail.jobs : [];
  const controls = attempt === run.attempt ? runControls(run, jobs) : { canRerunAll: false, canRerunFailed: false, canCancel: false };
  const runCommands = commandsForTarget(store.actionsCommands, run.repo, null, run.id);

  const requestLog = (jobId: string) => {
    setLogJobId(jobId);
    commands.actionsRequestLogTail(run.repo, run.id, attempt, jobId, null).then(reread, (e: unknown) => setProblem(problemText(e)));
  };

  const command = (send: () => Promise<string>) => {
    setProblem(null);
    send().catch((e: unknown) => setProblem(problemText(e)));
  };

  const tail = detail?.log_job_id === logJobId ? describeLogTail(detail?.log_tail ?? null) : describeLogTail(null);

  return (
    <div className="actions-detail">
      <h2 className="actions-pane-title">{run.name || run.workflow_name}</h2>
      <div className="actions-run-meta">
        <StatusBadge status={run.status} conclusion={run.conclusion} />
        <Tooltip label={run.head_sha}>
          {(trigger) => (
            <span className="mono" {...trigger}>{run.head_sha.slice(0, 7)}</span>
          )}
        </Tooltip>
        <Tooltip label={run.head_branch} truncated>
          {(trigger) => (
            <span className="mono actions-branch" {...trigger}>{run.head_branch}</span>
          )}
        </Tooltip>
        <span>{run.actor_login}</span>
        <span className="mono">{formatElapsed(run, now)}</span>
        {run.attempt > 1 && (
          <label className="actions-attempt">
            Attempt{" "}
            <select
              aria-label="Attempt"
              value={attempt}
              onChange={(e) => {
                const chosen = Number(e.target.value);
                followLatest.current = chosen === run.attempt;
                setAttempt(chosen);
                setLogJobId(null);
              }}
            >
              {Array.from({ length: run.attempt }, (_, i) => run.attempt - i).map((n) => (
                <option key={n} value={n}>{n}</option>
              ))}
            </select>
          </label>
        )}
      </div>

      <div className="actions-controls">
        <button type="button" className="button secondary" disabled={!controls.canRerunAll}
          onClick={() => command(() => commands.actionsRerunWorkflowRun(run.repo, run.id, run.attempt, false))}>
          Re-run all jobs
        </button>
        <button type="button" className="button secondary" disabled={!controls.canRerunFailed}
          onClick={() => command(() => commands.actionsRerunWorkflowRun(run.repo, run.id, run.attempt, true))}>
          Re-run failed jobs
        </button>
        <button type="button" className="button secondary" disabled={!controls.canCancel}
          onClick={() => command(() => commands.actionsCancelWorkflowRun(run.repo, run.id, run.attempt))}>
          Cancel run
        </button>
      </div>
      {runCommands.slice(0, 1).map((c) => (
        <CommandBanner key={c.action_id} state={c.state} text={commandText(c)} />
      ))}
      {(problem ?? readProblem) && <p className="actions-field-error" role="alert">{problem ?? readProblem}</p>}

      <h3 className="actions-pane-title">Jobs</h3>
      {detail === null || detail.jobs_read.state === "loading" || detail.jobs_read.state === "idle" ? (
        jobs.length === 0 && <p className="secondary" aria-busy="true">Reading jobs…</p>
      ) : detail.jobs_read.state === "failed" ? (
        <p className="actions-field-error" role="alert">Jobs could not be read: {detail.jobs_read.message}</p>
      ) : null}
      <ul className="actions-list" aria-label="Jobs">
        {jobs.map((job) => {
          const failedSteps = job.steps.filter((s) => isFailureConclusion(s.conclusion));
          return (
            <li key={job.id} className="actions-job-card" aria-label={`Job ${job.name}`}>
              <div className="actions-step-row actions-job-head">
                <span>{job.name}</span>
                <StatusBadge status={job.status} conclusion={job.conclusion} />
              </div>
              <ul className="actions-step-list" aria-label={`Steps of ${job.name}`}>
                {job.steps.map((step) => (
                  <li key={step.number} className="actions-step-row">
                    <span>{step.number}. {step.name}</span>
                    <span>
                      <StatusBadge status={step.status} conclusion={step.conclusion} />
                      {isFailureConclusion(step.conclusion) && (
                        <button type="button" className="actions-step-button" onClick={() => requestLog(job.id)}>Show log</button>
                      )}
                    </span>
                  </li>
                ))}
              </ul>
              {failedSteps.length === 0 && isFailureConclusion(job.conclusion) && (
                <button type="button" className="button secondary" onClick={() => requestLog(job.id)}>Show job tail</button>
              )}
              {logJobId === job.id && (
                <section className="actions-log-panel" aria-label="Log tail">
                  <strong>{tail.heading}</strong>
                  {tail.meta && <span className="secondary">{tail.meta}</span>}
                  {tail.text !== null && <pre className="actions-log-pre" tabIndex={0} aria-label="Log text">{tail.text}</pre>}
                  {tail.canRetry && (
                    <button type="button" className="button secondary" onClick={() => requestLog(job.id)}>Retry</button>
                  )}
                </section>
              )}
            </li>
          );
        })}
      </ul>
    </div>
  );
}

function DispatchForm({ repo, workflow, suggestedRef, lastSync, onClose }: {
  repo: string;
  workflow: ActionsWorkflow;
  suggestedRef: string;
  lastSync: SyncStatus | null;
  onClose: () => void;
}) {
  const [gitRef, setGitRef] = useState(suggestedRef);
  const [askedRef, setAskedRef] = useState(suggestedRef);
  // The answer with the exact (repository, workflow, ref) it was read for.
  const [result, setResult] = useState<{ key: string; value: DispatchSchemaResultView_Serialize } | null>(null);
  const [values, setValues] = useState<Record<string, string>>({});
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [sending, setSending] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const first = useRef<HTMLInputElement>(null);
  const form = useRef<HTMLFormElement>(null);

  useLayoutEffect(() => {
    first.current?.focus();
  }, []);

  // A typed ref is asked for once typing pauses, not only on blur; until its schema is in, the
  // previous ref's schema neither shows nor sends.
  useEffect(() => {
    const ref = gitRef.trim();
    if (ref === "" || ref === askedRef) return;
    const timer = setTimeout(() => setAskedRef(ref), REF_ASK_MS);
    return () => clearTimeout(timer);
  }, [gitRef, askedRef]);

  // Ask the engine to resolve the schema for the chosen ref, then read it after each sync.
  useEffect(() => {
    commands.actionsRequestDispatchSchema(repo, workflow.id, askedRef).catch((e: unknown) => setProblem(problemText(e)));
  }, [repo, workflow.id, askedRef]);
  const schemaKey = useRef("");
  useEffect(() => {
    let current = true;
    const asked = dispatchSchemaKey(repo, workflow.id, askedRef);
    commands.actionsDispatchSchema(repo, workflow.id, askedRef).then(
      (r) => {
        if (!current) return;
        setResult({ key: asked, value: r });
        const schema = dispatchSchemaFor(r.schema, repo, workflow.id, askedRef);
        if (schema !== null && schemaKey.current !== asked) {
          schemaKey.current = asked;
          setValues(initialDispatchInputs(schema));
          setErrors({});
        }
      },
      (e: unknown) => current && setProblem(problemText(e)),
    );
    return () => {
      current = false;
    };
  }, [repo, workflow.id, askedRef, lastSync]);

  const exact = dispatchSchemaKey(repo, workflow.id, gitRef);
  const answer = result !== null && result.key === exact ? result.value : null;
  const schema = dispatchSchemaFor(answer?.schema ?? null, repo, workflow.id, gitRef);

  const submit = async () => {
    if (schema === null) {
      // Not the schema of this ref yet: ask for it now, send nothing.
      if (gitRef.trim() !== "") setAskedRef(gitRef.trim());
      return;
    }
    const found = validateDispatchInputs(schema, gitRef, values);
    setErrors(found);
    const firstInvalid = Object.keys(found)[0];
    if (firstInvalid !== undefined) {
      const field = form.current?.querySelector<HTMLElement>(`[data-input="${firstInvalid}"]`);
      field?.focus();
      return;
    }
    setSending(true);
    setProblem(null);
    try {
      const inputs: Record<string, string> = {};
      for (const spec of schema.inputs) {
        const value = (values[spec.name] ?? "").trim();
        if (value) inputs[spec.name] = value;
      }
      await commands.actionsDispatchWorkflow(repo, workflow.id, gitRef.trim(), inputs);
      onClose();
    } catch (e) {
      setProblem(problemText(e));
    } finally {
      setSending(false);
    }
  };

  return (
    <form
      ref={form}
      className="actions-dispatch-form"
      aria-label={`Run ${workflow.name}`}
      onSubmit={(e) => {
        e.preventDefault();
        void submit();
      }}
      onKeyDown={(e) => {
        if (pressed(e, "dialog.cancel")) {
          e.preventDefault();
          onClose();
        }
      }}
    >
      <strong className="actions-dispatch-title">Run {workflow.name}</strong>
      <div className="actions-field">
        <label htmlFor="dispatch-ref">Branch or tag</label>
        <input
          id="dispatch-ref"
          ref={first}
          data-input="__ref"
          value={gitRef}
          onChange={(e) => setGitRef(e.target.value)}
          onBlur={() => gitRef.trim() && setAskedRef(gitRef.trim())}
          aria-invalid={errors.__ref !== undefined}
          aria-describedby={errors.__ref ? "dispatch-ref-error" : undefined}
        />
        {errors.__ref && <span id="dispatch-ref-error" className="actions-field-error">{errors.__ref}</span>}
      </div>
      {answer?.phase.state === "failed" && (
        <span className="actions-field-error" role="alert">Inputs could not be read: {answer.phase.message}</span>
      )}
      {schema === null && answer?.phase.state !== "failed" && (
        <span className="secondary" aria-busy="true">
          {gitRef.trim() === "" ? "Type a branch or tag to read its inputs." : `Reading inputs for ${gitRef.trim()}…`}
        </span>
      )}
      {errors.__schema && schema !== null && <span className="actions-field-error">{errors.__schema}</span>}
      {schema?.inputs.map((spec) => (
        <DispatchInput
          key={spec.name}
          spec={spec}
          value={values[spec.name] ?? ""}
          error={errors[spec.name]}
          onChange={(value) => {
            setValues((v) => ({ ...v, [spec.name]: value }));
            setErrors((current) => {
              if (current[spec.name] === undefined) return current;
              return Object.fromEntries(Object.entries(current).filter(([name]) => name !== spec.name));
            });
          }}
        />
      ))}
      {problem && <span className="actions-field-error" role="alert">{problem}</span>}
      <div className="actions-controls">
        <Tooltip label="Run workflow" keys={chips("dialog.confirm")}>
          {(trigger) => (
            <button type="submit" className="button primary" disabled={sending || schema === null} {...trigger}>
              Run workflow
            </button>
          )}
        </Tooltip>
        <Tooltip label="Cancel" keys={chips("dialog.cancel")}>
          {(trigger) => (
            <button type="button" className="button secondary" onClick={onClose} {...trigger}>
              Cancel
            </button>
          )}
        </Tooltip>
      </div>
    </form>
  );
}

function DispatchInput({ spec, value, error, onChange }: {
  spec: WorkflowInputSpecView_Serialize;
  value: string;
  error: string | undefined;
  onChange: (value: string) => void;
}) {
  const id = `dispatch-input-${spec.name}`;
  const label = `${spec.name}${spec.required ? " (required)" : ""}`;
  const options = spec.input_type === "choice" ? spec.options : spec.input_type === "boolean" ? ["true", "false"] : null;
  const described = [spec.description ? `${id}-description` : null, error ? `${id}-error` : null].filter(Boolean).join(" ") || undefined;
  return (
    <div className="actions-field">
      <label htmlFor={id}>{label}</label>
      {spec.description && <span id={`${id}-description`} className="actions-field-note">{spec.description}</span>}
      {options ? (
        <select id={id} data-input={spec.name} value={value} onChange={(e) => onChange(e.target.value)} aria-invalid={error !== undefined} aria-describedby={described}>
          {!options.includes(value) && <option value={value}>{value || "—"}</option>}
          {options.map((o) => (
            <option key={o} value={o}>{o}</option>
          ))}
        </select>
      ) : (
        <input
          id={id}
          data-input={spec.name}
          inputMode={spec.input_type === "number" ? "decimal" : undefined}
          value={value}
          onChange={(e) => onChange(e.target.value)}
          aria-invalid={error !== undefined}
          aria-describedby={described}
        />
      )}
      {error && <span id={`${id}-error`} className="actions-field-error">{error}</span>}
    </div>
  );
}
