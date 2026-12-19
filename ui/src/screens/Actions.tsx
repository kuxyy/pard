// The Actions screen (milestone 9): the runs of a repository, filtered like GitHub's run list, and
// an opened run in two panes: its jobs on the left, the chosen job's steps on the right with the
// bounded tail of a step's log. The run controls (re-run, cancel, workflow_dispatch) sit on the
// rows and in the run's pane. Network work happens only in the engine's `advance`: this screen
// registers demand and reads what the engine holds again after each sync.

import { useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import { createPortal } from "react-dom";
import {
  commands,
  type ActionsJobView_Serialize,
  type ActionsRunDetailView_Serialize,
  type DispatchSchemaResultView_Serialize,
  type SourcesView,
  type SyncStatus,
  type WorkflowInputSpecView_Serialize,
} from "../ipc/bindings.ts";
import { requestDetail } from "../detail/request.ts";
import { problemText } from "../ipc/use-event.ts";
import type { ActionsRun, ActionsWorkflow, Store } from "../store/store.ts";
import { isTyping } from "../shortcuts/go.ts";
import { Select } from "./Select.tsx";
import { RunFilterMenu } from "./RunFilterMenu.tsx";
import { BulkAction, BulkPill } from "./BulkPill.tsx";
import { useSelection } from "./use-selection.ts";
import { placeBox } from "./select-menu.ts";
import { usePresence } from "./use-presence.ts";
import { EmptyState } from "./EmptyState.tsx";
import { CheckIcon } from "../icons/CheckIcon.tsx";
import { CalendarIcon, ChevronIcon, ClockIcon, CrossMarkIcon, EllipsisIcon } from "../icons/GitHubIcons.tsx";
import { formatRunTimestamp, formatStepDuration } from "./relative-time.ts";
import {
  bulkRunPlan,
  checkTone,
  commandsForTarget,
  defaultJobId,
  describeLogTail,
  dispatchSchemaFor,
  dispatchSchemaKey,
  filterRuns,
  formatElapsed,
  initialDispatchInputs,
  isFailureConclusion,
  isRunActive,
  moveIndex,
  NO_RUN_FILTERS,
  runControls,
  runFacets,
  runsForFilter,
  runSubtitle,
  statusLabel,
  validateDispatchInputs,
  workflowsForRepo,
  commandText,
  type BulkRunCommand,
  type RunFilters,
  type RunFocus,
} from "./actions.ts";
import { Tooltip } from "./Tooltip.tsx";
import "./Actions.css";
import { useHints } from "../shortcuts/Keys.tsx";
import { hint } from "../shortcuts/hint-store.ts";
import { chips, pressed } from "../shortcuts/registry.ts";

/** How long typing in the ref field pauses before its dispatch schema is asked for. */
const REF_ASK_MS = 400;

interface Props {
  sources: SourcesView;
  store: Store;
  /** The last sync's status: a new one means `advance` ended, so the detail is read again. */
  lastSync: SyncStatus | null;
  /** A run to open at an attempt (an Inbox alert); a new object each time it is opened. */
  focus?: RunFocus | null;
  /** A dialog over the page holds the keys. */
  keysOff: boolean;
  onBack: () => void;
}

const runKey = (run: Pick<ActionsRun, "repo" | "id">) => `${run.repo}:${run.id}`;

export function Actions({ sources, store, lastSync, focus = null, keysOff, onBack }: Props) {
  const [repo, setRepo] = useState<string | null>(sources.repos[0] ?? null);
  const [filters, setFilters] = useState<RunFilters>(NO_RUN_FILTERS);
  const workflows = useMemo(() => workflowsForRepo(store.actionsWorkflows, repo), [store.actionsWorkflows, repo]);
  const repoRuns = useMemo(() => runsForFilter(store.actionsRuns, repo, null), [store.actionsRuns, repo]);
  const facets = useMemo(() => runFacets(repoRuns), [repoRuns]);
  const runs = useMemo(() => filterRuns(repoRuns, filters), [repoRuns, filters]);
  const [runIndex, setRunIndex] = useState(0);
  const [openRunKey, setOpenRunKey] = useState<string | null>(null);
  const [dispatching, setDispatching] = useState<ActionsWorkflow | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  // What the last bulk command did, and whether one is still in flight.
  const [bulkNote, setBulkNote] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // An Inbox alert's run: its repository, no filters, the run open at the alert's attempt.
  const [focusSeen, setFocusSeen] = useState<RunFocus | null>(null);
  if (focus !== null && focus !== focusSeen) {
    setFocusSeen(focus);
    setRepo(focus.repo);
    setFilters(NO_RUN_FILTERS);
    setOpenRunKey(focus.runKey);
    const index = runsForFilter(store.actionsRuns, focus.repo, null).findIndex((r) => runKey(r) === focus.runKey);
    setRunIndex(Math.max(index, 0));
  }

  const openRun = openRunKey === null ? null : (store.actionsRuns.get(openRunKey) ?? null);
  const listMode = useRef<HTMLDivElement>(null);
  const runList = useRef<HTMLUListElement>(null);
  const detailPane = useRef<HTMLElement>(null);

  // The keys follow what is shown: the run list, or the opened run.
  const detailOpen = openRun !== null;
  useLayoutEffect(() => {
    if (detailOpen) detailPane.current?.focus();
    else (runList.current ?? listMode.current)?.focus();
  }, [detailOpen, focusSeen]);

  // Keyboard moves don't scroll an aria-activedescendant list by themselves: keep the active row in view.
  const activeRunId = runs[runIndex]?.id;
  useEffect(() => {
    if (activeRunId !== undefined) runList.current?.querySelector(`#run-${activeRunId}`)?.scrollIntoView({ block: "nearest" });
  }, [activeRunId, detailOpen]);

  const now = useNow(repoRuns.some((r) => isRunActive(r.status)) || (openRun !== null && isRunActive(openRun.status)));

  const runKeys = useMemo(() => runs.map(runKey), [runs]);
  // The checked runs (docs/prd.md › Actions). Only the runs the list shows count: a filter or a
  // sync that hides one drops it from the selection.
  const selection = useSelection(runKeys);
  const selectedRuns = useMemo(() => runs.filter((r) => selection.state.keys.has(runKey(r))), [runs, selection.state.keys]);
  const checkAll = () => {
    setBulkNote(null);
    selection.selectAll(runKeys[runIndex] ?? null);
  };
  const checkRun = (key: string, range: boolean) => {
    setBulkNote(null);
    if (range) selection.extend(key, runKeys[runIndex] ?? null);
    else selection.toggle(key);
  };
  const uncheckAll = () => {
    setBulkNote(null);
    selection.clear();
  };

  const dispatchable = workflows.filter((w) => w.dispatchable);
  // The filtered workflow when it can be run by hand, else the first one that can.
  const dispatchTarget = dispatchable.find((w) => w.id === filters.workflowId) ?? dispatchable[0] ?? null;

  const filter = (patch: Partial<RunFilters>) => {
    setFilters((f) => ({ ...f, ...patch }));
    setRunIndex(0);
  };

  const send = (command: () => Promise<string>) => {
    setProblem(null);
    command().catch((e: unknown) => setProblem(problemText(e)));
  };

  /**
   * Applies `command` to the selected runs it fits, leaves the rest alone and, once every write
   * has answered, says how many went through, how many failed (and why) and how many it skipped.
   * The runs that failed stay checked; none can be sent twice while the batch is in flight.
   */
  const bulk = (command: BulkRunCommand) => {
    if (busy) return;
    const { eligible, skipped } = bulkRunPlan(selectedRuns, command);
    const done = command === "cancel" ? "Cancelled" : "Re-ran failed jobs of";
    const none = command === "cancel" ? "No selected run is in progress." : "No selected run has failed jobs.";
    const count = (n: number) => (n === 1 ? "1 run" : `${n} runs`);
    setProblem(null);
    if (eligible.length === 0) {
      setBulkNote(none);
      return;
    }
    const send = (r: ActionsRun) =>
      command === "cancel"
        ? commands.actionsCancelWorkflowRun(r.repo, r.id, r.attempt)
        : commands.actionsRerunWorkflowRun(r.repo, r.id, r.attempt, true);
    setBulkNote(null);
    setBusy(true);
    void Promise.allSettled(eligible.map(send)).then((results) => {
      const sent: string[] = [];
      const failed: string[] = [];
      const reasons: string[] = [];
      results.forEach((result, i) => {
        const run = eligible[i];
        if (result.status === "fulfilled" && run !== undefined) sent.push(runKey(run));
        else if (result.status === "rejected") {
          reasons.push(problemText(result.reason));
          if (run !== undefined) failed.push(runKey(run));
        }
      });
      selection.retain(failed);
      setBusy(false);
      const skippedText = skipped > 0 ? ` Skipped ${count(skipped)}: ${command === "cancel" ? "not in progress" : "no failed jobs"}.` : "";
      if (reasons.length === 0) {
        setBulkNote(`${done} ${count(sent.length)}.${skippedText}`);
        return;
      }
      const lead = sent.length === 0 ? "Nothing sent." : `${done} ${sent.length} of ${count(eligible.length)}.`;
      const why = (reasons[0] ?? "").trim().replace(/[.!]?$/, ".");
      setBulkNote(`${lead} ${reasons.length} failed: ${why}${skippedText}`);
    });
  };

  const onListKey = (event: KeyboardEvent<HTMLDivElement>) => {
    if (keysOff) return;
    // A row's menu or a filter keeps its keys: only the list (or the empty screen) takes them.
    if (event.target !== runList.current && event.target !== listMode.current) return;
    if (pressed(event, "list.selectDown", "list.selectUp")) {
      // Before the plain moves: J and the arrows match with Shift held too.
      event.preventDefault();
      const next = moveIndex(runIndex, pressed(event, "list.selectDown") ? 1 : -1, runs.length);
      const target = runKeys[next];
      if (target !== undefined) {
        setRunIndex(next);
        setBulkNote(null);
        selection.extend(target, runKeys[runIndex] ?? null);
      }
    } else if (pressed(event, "list.toggleSelect")) {
      const current = runKeys[runIndex];
      if (current !== undefined) {
        event.preventDefault();
        checkRun(current, false);
      }
    } else if (pressed(event, "list.selectAll")) {
      event.preventDefault();
      if (runKeys.length > 0) checkAll();
    } else if (pressed(event, "actions.rerunFailed", "actions.cancel")) {
      if (selectedRuns.length > 0) {
        event.preventDefault();
        bulk(pressed(event, "actions.cancel") ? "cancel" : "rerun-failed");
      }
    } else if (pressed(event, "list.clearSelection") && selectedRuns.length > 0) {
      event.preventDefault();
      uncheckAll();
    } else if (pressed(event, "row.down")) {
      event.preventDefault();
      setRunIndex((i) => moveIndex(i, 1, runs.length));
    } else if (pressed(event, "row.up")) {
      event.preventDefault();
      setRunIndex((i) => moveIndex(i, -1, runs.length));
    } else if (pressed(event, "actions.open")) {
      const run = runs[runIndex];
      if (run) {
        event.preventDefault();
        setOpenRunKey(runKey(run));
      }
    } else if (pressed(event, "actions.dispatch")) {
      if (dispatchTarget) {
        event.preventDefault();
        setDispatching(dispatchTarget);
      }
    } else if (pressed(event, "row.back")) {
      event.preventDefault();
      onBack();
    }
  };

  useHints(
    "page",
    detailOpen
      ? [hint("job", "row.down", "row.up"), hint("runs", "row.back")]
      : selectedRuns.length > 0
        ? [
            hint("range", "list.selectDown", "list.selectUp"),
            hint("select all", "list.selectAll"),
            hint("re-run failed", "actions.rerunFailed"),
            hint("cancel", "actions.cancel"),
            hint("clear", "list.clearSelection"),
          ]
        : [
          hint("move", "row.down", "row.up"),
          hint("select", "list.toggleSelect"),
          hint("open", "row.open"),
          ...(dispatchTarget ? [hint("run workflow", "actions.dispatch")] : []),
          hint("back", "row.back"),
        ],
  );

  const repoCommands = commandsForTarget(store.actionsCommands, repo, null, null);

  if (openRun) {
    const attempt = focusSeen?.runKey === openRunKey ? focusSeen.attempt : undefined;
    return (
      <section className="page actions-screen" aria-label="Actions">
        <RunDetail
          key={`${openRunKey}@${attempt ?? "latest"}`}
          paneRef={detailPane}
          run={openRun}
          store={store}
          lastSync={lastSync}
          now={now}
          initialAttempt={attempt}
          keysOff={keysOff}
          onClose={() => setOpenRunKey(null)}
        />
      </section>
    );
  }

  const count = runs.length === 1 ? "1 workflow run" : `${runs.length} workflow runs`;
  return (
    <section className="page actions-screen" aria-label="Actions">
      <div ref={listMode} className="actions-list-mode" tabIndex={-1} onKeyDown={onListKey}>
        <header className="actions-toolbar">
          <div className="actions-toolbar-side">
            <span className="actions-count">{count}</span>
            <Select
              aria-label="Repository"
              className="actions-filter"
              value={repo ?? ""}
              onChange={(value) => {
                setRepo(value || null);
                setFilters(NO_RUN_FILTERS);
                setRunIndex(0);
                uncheckAll();
              }}
              options={sources.repos.map((r) => ({ value: r, label: r }))}
            />
            {dispatchTarget && (
              <Tooltip label="Run workflow" keys={chips("actions.dispatch")}>
                {(trigger) => (
                  <button
                    type="button"
                    className="button secondary actions-small-button"
                    onClick={() => setDispatching(dispatchTarget)}
                    {...trigger}
                  >
                    Run workflow
                  </button>
                )}
              </Tooltip>
            )}
          </div>
          <RunFilterMenu filters={filters} facets={facets} workflows={workflows} onChange={filter} />
        </header>

        {repoCommands.slice(0, 1).map((c) => (
          <CommandBanner key={c.action_id} state={c.state} text={commandText(c)} />
        ))}
        {problem && <p className="actions-field-error" role="alert">{problem}</p>}
        {bulkNote && <p className="actions-bulk-note" role="status">{bulkNote}</p>}

        {dispatching && repo && (
          <DispatchForm
            repo={repo}
            workflows={dispatchable}
            initial={dispatching}
            suggestedRef={(w) => repoRuns.find((r) => r.workflow_id === w.id)?.head_branch ?? "main"}
            lastSync={lastSync}
            onClose={() => {
              setDispatching(null);
              (runList.current ?? listMode.current)?.focus();
            }}
          />
        )}

        <div className="actions-runs-area">
          {runs.length === 0 ? (
            repoRuns.length === 0 ? (
              <EmptyState title="No runs yet" text="Runs of this repository appear here after the next sync." />
            ) : (
              <EmptyState title="No matching runs" text="No run of this repository passes these filters." />
            )
          ) : (
            <ul
              ref={runList}
              className={selectedRuns.length > 0 ? "actions-runs selecting" : "actions-runs"}
              role="listbox"
              aria-multiselectable={selectedRuns.length > 0}
              aria-label="Runs"
              tabIndex={0}
              aria-activedescendant={runs[runIndex] ? `run-${runs[runIndex].id}` : undefined}
            >
              {runs.map((run, index) => (
                <RunRow
                  key={run.id}
                  run={run}
                  store={store}
                  now={now}
                  active={index === runIndex}
                  checked={selection.has(runKey(run))}
                  selecting={selectedRuns.length > 0}
                  onToggle={(range) => {
                    checkRun(runKey(run), range);
                    // Shift holds the mouse-down's focus move back: the keys stay with the list.
                    if (range) runList.current?.focus();
                  }}
                  onRange={() => {
                    setRunIndex(index);
                    checkRun(runKey(run), true);
                    runList.current?.focus();
                  }}
                  onOpen={() => {
                    setRunIndex(index);
                    setOpenRunKey(runKey(run));
                  }}
                  onCommand={send}
                />
              ))}
            </ul>
          )}
          <BulkPill
            count={selectedRuns.length}
            busy={busy}
            onClear={() => {
              uncheckAll();
              runList.current?.focus();
            }}
          >
            {selectedRuns.length < runs.length && (
              <BulkAction
                label="Select all"
                shortcut="list.selectAll"
                disabled={busy}
                onClick={() => {
                  checkAll();
                  runList.current?.focus();
                }}
              />
            )}
            <BulkAction
              label="Re-run failed jobs"
              shortcut="actions.rerunFailed"
              disabled={busy}
              onClick={() => {
                bulk("rerun-failed");
                runList.current?.focus();
              }}
            />
            <BulkAction
              label="Cancel run"
              shortcut="actions.cancel"
              disabled={busy}
              onClick={() => {
                bulk("cancel");
                runList.current?.focus();
              }}
            />
          </BulkPill>
        </div>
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

/** A check icon with its state in words for a screen reader. */
function StatusMark({ status, conclusion, size }: { status: string; conclusion: string | null | undefined; size: number }) {
  return (
    <>
      <CheckIcon tone={checkTone(status, conclusion)} size={size} />
      <span className="actions-sr">{statusLabel(status, conclusion)}</span>
    </>
  );
}

function BranchPill({ branch }: { branch: string }) {
  return (
    <span className="pill actions-branch-pill">
      <Tooltip label={branch} truncated>
        {(trigger) => (
          <span className="branch pill-text" {...trigger}>
            {branch}
          </span>
        )}
      </Tooltip>
    </span>
  );
}

function RunRow({ run, store, now, active, checked, selecting, onToggle, onRange, onOpen, onCommand }: {
  run: ActionsRun;
  store: Store;
  now: number;
  active: boolean;
  checked: boolean;
  /** Some run is checked: `aria-selected` then says which. */
  selecting: boolean;
  /** The checkbox: toggles the run, or with Shift extends the range to it. */
  onToggle: (range: boolean) => void;
  /** A Shift click on the row: extends the range to it. */
  onRange: () => void;
  onOpen: () => void;
  onCommand: (command: () => Promise<string>) => void;
}) {
  const title = run.name || run.workflow_name;
  const { lead, detail } = runSubtitle(run, store.pullRequests.values());
  const controls = runControls(run, []);
  const items: MenuItem[] = [
    ...(controls.canRerunAll
      ? [{ label: "Re-run all jobs", onSelect: () => onCommand(() => commands.actionsRerunWorkflowRun(run.repo, run.id, run.attempt, false)) }]
      : []),
    ...(controls.canRerunFailed
      ? [{ label: "Re-run failed jobs", onSelect: () => onCommand(() => commands.actionsRerunWorkflowRun(run.repo, run.id, run.attempt, true)) }]
      : []),
    ...(controls.canCancel
      ? [{ label: "Cancel run", onSelect: () => onCommand(() => commands.actionsCancelWorkflowRun(run.repo, run.id, run.attempt)) }]
      : []),
  ];
  const running = isRunActive(run.status);
  return (
    <li
      id={`run-${run.id}`}
      role="option"
      aria-selected={selecting ? checked : active}
      data-checked={checked ? "true" : undefined}
      className={`actions-run-row hoverable${active || checked ? " selected" : ""}${active ? " active" : ""}${checked ? " checked" : ""}`}
      onMouseDown={(e) => {
        if (e.shiftKey) e.preventDefault();
      }}
      onClick={(e) => {
        if (e.target instanceof Element && e.target.closest(".row-check")) onToggle(e.shiftKey);
        else if (e.shiftKey) onRange();
        else onOpen();
      }}
    >
      <span className={`row-check checkbox${checked ? " checked" : ""}`} aria-hidden="true" />
      <span className="actions-run-icon">
        <StatusMark status={run.status} conclusion={run.conclusion} size={14} />
      </span>
      <span className="actions-run-main">
        <Tooltip label={title} truncated>
          {(trigger) => (
            <span className="actions-run-title" {...trigger}>
              {title}
            </span>
          )}
        </Tooltip>
        <Tooltip label={`${lead}: ${detail}`} truncated>
          {(trigger) => (
            <span className="actions-run-subtitle" {...trigger}>
              <span className="actions-run-lead">{lead}</span>: {detail}
            </span>
          )}
        </Tooltip>
      </span>
      <span className="actions-run-branch">
        <BranchPill branch={run.head_branch} />
      </span>
      <span className="actions-run-timing">
        <span className="actions-run-when">
          <CalendarIcon />
          <span>{formatRunTimestamp(run.created_at, now)}</span>
        </span>
        <span className={running ? "actions-run-duration running" : "actions-run-duration"}>
          <ClockIcon />
          <span>{running ? "In progress" : formatElapsed(run, now)}</span>
        </span>
      </span>
      <span className="actions-run-menu">
        {items.length > 0 && <ActionMenu label={`Actions for run ${lead}`} items={items} />}
      </span>
    </li>
  );
}

interface MenuItem {
  label: string;
  onSelect: () => void;
}

/**
 * A quiet `…` button that opens a small menu of commands, in <body> so a scrolled list never cuts
 * it off. `↑`/`↓` move, `Enter` or `Space` pick, `Esc` closes; its keys and clicks stay in the menu.
 */
function ActionMenu({ label, items }: { label: string; items: readonly MenuItem[] }) {
  const [at, setAt] = useState<number | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const open = at !== null;
  const present = usePresence(open, menu);

  const close = () => {
    setAt(null);
    button.current?.focus();
  };

  useLayoutEffect(() => {
    const from = button.current;
    const box = menu.current;
    if (at === null || from === null || box === null) return;
    const { top, left } = placeBox(
      from.getBoundingClientRect(),
      { width: box.offsetWidth, height: box.offsetHeight },
      { width: window.innerWidth, height: window.innerHeight },
    );
    box.style.top = `${top}px`;
    box.style.left = `${left}px`;
    box.querySelectorAll<HTMLElement>("[role=menuitem]")[at]?.focus();
  }, [at]);

  useLayoutEffect(() => {
    if (!open) return;
    const outside = (e: PointerEvent) => {
      if (!(e.target instanceof Node)) return;
      if (!button.current?.contains(e.target) && !menu.current?.contains(e.target)) setAt(null);
    };
    window.addEventListener("pointerdown", outside, true);
    return () => window.removeEventListener("pointerdown", outside, true);
  }, [open]);

  const pick = (item: MenuItem | undefined) => {
    close();
    item?.onSelect();
  };

  const onMenuKey = (e: KeyboardEvent) => {
    e.stopPropagation();
    if (pressed(e, "menu.down", "menu.up")) {
      e.preventDefault();
      const step = pressed(e, "menu.down") ? 1 : -1;
      setAt((n) => ((n ?? 0) + step + items.length) % items.length);
    } else if (pressed(e, "menu.choose", "menu.toggle")) {
      e.preventDefault();
      pick(items[at ?? 0]);
    } else if (pressed(e, "menu.close")) {
      e.preventDefault();
      close();
    }
  };

  return (
    <>
      <Tooltip label={label}>
        {(trigger) => (
          <button
            ref={button}
            type="button"
            className="actions-icon-button hoverable"
            aria-label={label}
            aria-haspopup="menu"
            aria-expanded={open}
            onClick={(e) => {
              e.stopPropagation();
              setAt(open ? null : 0);
            }}
            {...trigger}
          >
            <EllipsisIcon />
          </button>
        )}
      </Tooltip>
      {present &&
        createPortal(
          <div
            ref={menu}
            data-state={open ? "open" : "closed"}
            className="menu actions-menu surface"
            role="menu"
            aria-label={label}
            tabIndex={-1}
            onKeyDown={onMenuKey}
            // The menu lives in <body>, but React still bubbles its events to the row under it.
            onClick={(e) => e.stopPropagation()}
            onMouseDown={(e) => e.stopPropagation()}
          >
            {items.map((item, index) => (
              <div
                key={item.label}
                role="menuitem"
                tabIndex={index === at ? 0 : -1}
                className={index === at ? "option active" : "option"}
                onMouseMove={() => setAt(index)}
                onClick={() => pick(item)}
              >
                <span className="option-label">{item.label}</span>
              </div>
            ))}
          </div>,
          document.body,
        )}
    </>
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

/** The step whose log tail is open under it; `step: null` is the job's own tail. */
interface OpenTail {
  jobId: string;
  step: number | null;
}

function RunDetail({
  paneRef,
  run,
  store,
  lastSync,
  now,
  initialAttempt,
  keysOff,
  onClose,
}: {
  /** The region that takes the keys of the opened run. */
  paneRef: RefObject<HTMLElement | null>;
  run: ActionsRun;
  store: Store;
  lastSync: SyncStatus | null;
  now: number;
  /** The attempt an Inbox alert named; the latest one otherwise. */
  initialAttempt?: number | undefined;
  /** A dialog over the page holds the keys. */
  keysOff: boolean;
  onClose: () => void;
}) {
  const [attempt, setAttempt] = useState(initialAttempt ?? run.attempt);
  // A newer attempt replaces the summary: follow it unless the user (or an alert) chose an older one.
  const followLatest = useRef(initialAttempt === undefined || initialAttempt === run.attempt);
  useEffect(() => {
    if (followLatest.current) setAttempt(run.attempt);
  }, [run.attempt]);
  const [logJobId, setLogJobId] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [chosenJobId, setChosenJobId] = useState<string | null>(null);
  const [openTail, setOpenTail] = useState<OpenTail | null>(null);

  useEffect(() => {
    requestDetail({ kind: "run", repo: run.repo, runId: run.id, attempt }).catch((e: unknown) => setProblem(problemText(e)));
  }, [run.repo, run.id, attempt, run.updated_at]);

  const { detail, problem: readProblem, reread } = useRunDetail(run.repo, run.id, attempt, logJobId, lastSync, run.updated_at);
  const jobs = detail?.attempt === attempt ? detail.jobs : [];
  const controls = attempt === run.attempt ? runControls(run, jobs) : { canRerunAll: false, canRerunFailed: false, canCancel: false };
  const runCommands = commandsForTarget(store.actionsCommands, run.repo, null, run.id);
  // The chosen job while it is in the list; else the first failed one, else the first.
  const jobId = jobs.some((j) => j.id === chosenJobId) ? chosenJobId : defaultJobId(jobs);
  const job = jobs.find((j) => j.id === jobId) ?? null;

  const requestLog = (id: string) => {
    setLogJobId(id);
    commands.actionsRequestLogTail(run.repo, run.id, attempt, id, null).then(reread, (e: unknown) => setProblem(problemText(e)));
  };

  const toggleTail = (id: string, step: number | null) => {
    if (openTail?.jobId === id && openTail.step === step) {
      setOpenTail(null);
      return;
    }
    setOpenTail({ jobId: id, step });
    // The job's tail already asked for stays: opening another step of it spends nothing.
    if (logJobId !== id) requestLog(id);
  };

  const command = (send: () => Promise<string>) => {
    setProblem(null);
    send().catch((e: unknown) => setProblem(problemText(e)));
  };

  const moveJob = (delta: -1 | 1) => {
    const index = jobs.findIndex((j) => j.id === jobId);
    const next = jobs[moveIndex(index, delta, jobs.length)];
    if (next) setChosenJobId(next.id);
  };

  const onKey = (e: KeyboardEvent<HTMLElement>) => {
    if (keysOff || isTyping(e.target)) return;
    // A drop-down keeps the letters: no shortcut acts while it holds the focus.
    const inSelect = e.target instanceof HTMLElement && e.target.getAttribute("role") === "combobox";
    if (!inSelect && pressed(e, "row.down")) {
      e.preventDefault();
      moveJob(1);
    } else if (!inSelect && pressed(e, "row.up")) {
      e.preventDefault();
      moveJob(-1);
    } else if (pressed(e, "row.back")) {
      e.preventDefault();
      onClose();
    }
  };

  const tail = detail?.log_job_id === logJobId ? describeLogTail(detail?.log_tail ?? null) : describeLogTail(null);
  const jobsLoading = detail === null || detail.jobs_read.state === "loading" || detail.jobs_read.state === "idle";
  const title = run.name || run.workflow_name;

  return (
    <section ref={paneRef} className="actions-detail" aria-label="Run detail" tabIndex={-1} onKeyDown={onKey}>
      <aside className="actions-jobs-pane" aria-label="Jobs pane">
        <div className="actions-run-head">
          <Tooltip label="Back to runs" keys={chips("row.back")}>
            {(trigger) => (
              <button type="button" className="button tertiary actions-back" onClick={onClose} {...trigger}>
                <ChevronIcon direction="right" size={14} className="actions-back-icon" />
                Back
              </button>
            )}
          </Tooltip>
          <Tooltip label={title} truncated>
            {(trigger) => (
              <h2 className="actions-detail-title" {...trigger}>
                {title}
              </h2>
            )}
          </Tooltip>
          <div className="actions-run-meta">
            <StatusMark status={run.status} conclusion={run.conclusion} size={14} />
            <BranchPill branch={run.head_branch} />
            <span>{run.actor_login}</span>
            <span className="num">{formatElapsed(run, now)}</span>
          </div>
          {run.attempt > 1 && (
            <label className="actions-attempt">
              Attempt{" "}
              <Select
                aria-label="Attempt"
                value={String(attempt)}
                onChange={(value) => {
                  const chosen = Number(value);
                  followLatest.current = chosen === run.attempt;
                  setAttempt(chosen);
                  setLogJobId(null);
                  setOpenTail(null);
                }}
                options={Array.from({ length: run.attempt }, (_, i) => String(run.attempt - i)).map((n) => ({ value: n, label: n }))}
              />
            </label>
          )}
          <div className="actions-controls">
            <button type="button" className="button secondary actions-small-button" disabled={!controls.canRerunAll}
              onClick={() => command(() => commands.actionsRerunWorkflowRun(run.repo, run.id, run.attempt, false))}>
              Re-run all jobs
            </button>
            <button type="button" className="button secondary actions-small-button" disabled={!controls.canRerunFailed}
              onClick={() => command(() => commands.actionsRerunWorkflowRun(run.repo, run.id, run.attempt, true))}>
              Re-run failed jobs
            </button>
            <button type="button" className="button secondary actions-small-button" disabled={!controls.canCancel}
              onClick={() => command(() => commands.actionsCancelWorkflowRun(run.repo, run.id, run.attempt))}>
              Cancel run
            </button>
          </div>
          {runCommands.slice(0, 1).map((c) => (
            <CommandBanner key={c.action_id} state={c.state} text={commandText(c)} />
          ))}
          {(problem ?? readProblem) && <p className="actions-field-error" role="alert">{problem ?? readProblem}</p>}
        </div>

        <h3 className="actions-pane-title">Jobs</h3>
        {jobsLoading ? (
          jobs.length === 0 && <p className="secondary" aria-busy="true">Reading jobs…</p>
        ) : detail.jobs_read.state === "failed" ? (
          <p className="actions-field-error" role="alert">Jobs could not be read: {detail.jobs_read.message}</p>
        ) : null}
        <ul className="actions-jobs" aria-label="Jobs">
          {jobs.map((j) => (
            <li key={j.id}>
              <button
                type="button"
                className={j.id === jobId ? "actions-job hoverable selected" : "actions-job hoverable"}
                aria-current={j.id === jobId ? "true" : undefined}
                onClick={() => setChosenJobId(j.id)}
              >
                <StatusMark status={j.status} conclusion={j.conclusion} size={14} />
                <span className="actions-job-name">{j.name}</span>
                <span className="actions-duration">{formatStepDuration(j.started_at, j.completed_at, now)}</span>
              </button>
            </li>
          ))}
        </ul>
      </aside>

      <section className="actions-steps-pane" aria-label="Job steps">
        <header className="actions-job-bar">
          {job && (
            <>
              <CheckIcon tone={checkTone(job.status, job.conclusion)} size={14} />
              <h2 className="actions-job-title">
                <span className="actions-job-workflow">{run.workflow_name}/</span>
                {job.name}
              </h2>
            </>
          )}
          <span className="actions-spacer" />
          <Tooltip label="Close run" keys={chips("row.back")}>
            {(trigger) => (
              <button type="button" className="actions-icon-button hoverable" aria-label="Close run" onClick={onClose} {...trigger}>
                <CrossMarkIcon />
              </button>
            )}
          </Tooltip>
        </header>
        {job ? (
          <JobSteps
            job={job}
            now={now}
            openTail={openTail}
            tail={logJobId === job.id ? tail : describeLogTail(null)}
            onToggle={(step) => toggleTail(job.id, step)}
            onRetry={() => requestLog(job.id)}
          />
        ) : (
          <div className="actions-steps-empty">
            <EmptyState
              title={jobsLoading ? "Reading jobs" : "No jobs"}
              text={jobsLoading ? "The jobs of this run appear after the next sync." : "This attempt ran no job."}
            />
          </div>
        )}
      </section>
    </section>
  );
}

function JobSteps({ job, now, openTail, tail, onToggle, onRetry }: {
  job: ActionsJobView_Serialize;
  now: number;
  openTail: OpenTail | null;
  tail: ReturnType<typeof describeLogTail>;
  onToggle: (step: number | null) => void;
  onRetry: () => void;
}) {
  const failedSteps = job.steps.filter((s) => isFailureConclusion(s.conclusion));
  const isOpen = (step: number | null) => openTail?.jobId === job.id && openTail.step === step;
  return (
    <>
      <ol className="actions-steps" aria-label={`Steps of ${job.name}`}>
        {job.steps.map((step) => {
          const tone = checkTone(step.status, step.conclusion);
          // Only a step that ran has a log to open.
          const hasLog = tone === "success" || tone === "failure";
          const open = hasLog && isOpen(step.number);
          const content: ReactNode = (
            <>
              <StatusMark status={step.status} conclusion={step.conclusion} size={14} />
              {hasLog ? (
                <ChevronIcon direction={open ? "down" : "right"} size={14} className="actions-step-chevron" />
              ) : (
                <span className="actions-step-chevron" />
              )}
              <span className="actions-step-name">{step.name}</span>
              <span className="actions-duration">{formatStepDuration(step.started_at, step.completed_at, now)}</span>
            </>
          );
          return (
            <li key={step.number} className="actions-step">
              {hasLog ? (
                <button type="button" className="actions-step-row hoverable" aria-expanded={open} onClick={() => onToggle(step.number)}>
                  {content}
                </button>
              ) : (
                <div className="actions-step-row quiet">{content}</div>
              )}
              {open && <LogTail tail={tail} onRetry={onRetry} />}
            </li>
          );
        })}
      </ol>
      {failedSteps.length === 0 && isFailureConclusion(job.conclusion) && (
        <div className="actions-job-tail">
          <button type="button" className="button secondary actions-small-button" aria-expanded={isOpen(null)} onClick={() => onToggle(null)}>
            Show job tail
          </button>
          {isOpen(null) && <LogTail tail={tail} onRetry={onRetry} />}
        </div>
      )}
    </>
  );
}

function LogTail({ tail: read, onRetry }: { tail: ReturnType<typeof describeLogTail>; onRetry: () => void }) {
  // The panel opens on a request: until the engine has read the tail, it is loading.
  const tail = read.kind === "idle" ? describeLogTail({ state: "loading" }) : read;
  return (
    <section className="actions-log-panel" aria-label="Log tail">
      <strong>{tail.heading}</strong>
      {tail.meta && <span className="secondary">{tail.meta}</span>}
      {tail.text !== null && <pre className="code-block actions-log-pre" tabIndex={0} aria-label="Log text">{tail.text}</pre>}
      {tail.canRetry && (
        <button type="button" className="button secondary actions-small-button" onClick={onRetry}>Retry</button>
      )}
    </section>
  );
}

function DispatchForm({ repo, workflows, initial, suggestedRef, lastSync, onClose }: {
  repo: string;
  /** The workflows that can be run by hand; more than one adds a Workflow menu. */
  workflows: readonly ActionsWorkflow[];
  initial: ActionsWorkflow;
  /** The ref the field starts on for a workflow: the branch of its latest run. */
  suggestedRef: (workflow: ActionsWorkflow) => string;
  lastSync: SyncStatus | null;
  onClose: () => void;
}) {
  const [workflow, setWorkflow] = useState(initial);
  const [gitRef, setGitRef] = useState(() => suggestedRef(initial));
  const [askedRef, setAskedRef] = useState(() => suggestedRef(initial));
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
      {workflows.length > 1 && (
        <div className="actions-field">
          <label htmlFor="dispatch-workflow">Workflow</label>
          <Select
            id="dispatch-workflow"
            value={workflow.id}
            onChange={(value) => {
              const chosen = workflows.find((w) => w.id === value);
              if (!chosen) return;
              const ref = suggestedRef(chosen);
              setWorkflow(chosen);
              setGitRef(ref);
              setAskedRef(ref);
              setErrors({});
              setProblem(null);
            }}
            options={workflows.map((w) => ({ value: w.id, label: w.name }))}
          />
        </div>
      )}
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
        <Select
          id={id}
          data-input={spec.name}
          value={value}
          onChange={onChange}
          aria-invalid={error !== undefined}
          aria-describedby={described}
          options={[
            ...(options.includes(value) ? [] : [{ value, label: value || "—" }]),
            ...options.map((o) => ({ value: o, label: o })),
          ]}
        />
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
