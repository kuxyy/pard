import { useEffect, useState } from "react";
import { commands, events } from "../ipc/bindings.ts";
import { problemText, useEvent } from "../ipc/use-event.ts";
import { CheckIcon } from "../icons/CheckIcon.tsx";
import { prKey, type PullRequest } from "../store/store.ts";
import { CheckRow } from "./PrDetail.tsx";
import { sortChecks, type Check } from "./pr-detail.ts";
import { checkSummary } from "./pr-list.ts";
import { Tooltip } from "./Tooltip.tsx";
import { prIconState } from "./issue-list.ts";
import { PrStateChip } from "./PrStateChip.tsx";
import { summarizePrState } from "./pr-state.ts";

/**
 * The pull requests that close the open issue, each with its current state and checks. A PR's
 * checks open under it, read from the cache for its current head; the failed step shows there.
 */
export function LinkedPullRequests({ prs, onOpen }: { prs: readonly PullRequest[]; onOpen: (key: string) => void }) {
  if (prs.length === 0) return null;
  return (
    <div className="side-group" role="group" aria-label="Pull requests">
      <h2 className="side-heading">Pull requests</h2>
      <ul className="linked-prs">
        {prs.map((pr) => (
          <LinkedPr key={pr.node_id} pr={pr} onOpen={onOpen} />
        ))}
      </ul>
    </div>
  );
}

function LinkedPr({ pr, onOpen }: { pr: PullRequest; onOpen: (key: string) => void }) {
  const [open, setOpen] = useState(false);
  const checks = useHeadChecks(open ? pr : null);
  const summary = checkSummary(pr);
  const key = prKey(pr);
  // An open pull request says what it waits for; a merged or closed one keeps its check icon.
  const state = summarizePrState([{ key, number: pr.number, title: pr.title, state: prIconState(pr), group: pr.group }]);
  return (
    <li className="linked-pr">
      <div className="linked-pr-head">
        {state === null ? <CheckIcon tone={summary.tone} /> : <PrStateChip summary={state} />}
        <button type="button" className="side-link" aria-label={`Open ${key} ${pr.title}`} onClick={() => onOpen(key)}>
          <span className="id">#{pr.number}</span>
          <Tooltip label={pr.title} truncated>
            {(trigger) => (
              <span className={pr.state === "open" ? "side-link-title" : "side-link-title closed"} {...trigger}>{pr.title}</span>
            )}
          </Tooltip>
        </button>
      </div>
      <button
        type="button"
        className="button tertiary linked-pr-toggle"
        aria-expanded={open}
        aria-label={`${open ? "Hide" : "Show"} checks of ${key}`}
        onClick={() => setOpen(!open)}
      >
        {summary.text}
      </button>
      {open &&
        (checks.problem !== null ? (
          <p className="problem" role="alert">
            {checks.problem}
          </p>
        ) : (
          <ul className="check-list" aria-label={`Checks of ${key}`}>
            {checks.list.map((c) => (
              <CheckRow key={c.context_key} check={c} />
            ))}
          </ul>
        ))}
    </li>
  );
}

/** The checks of the PR's current head from the cache, read again when the engine says the PR changed. */
function useHeadChecks(pr: PullRequest | null): { list: Check[]; problem: string | null } {
  const [state, setState] = useState<{ head: string | null; list: Check[]; problem: string | null }>({
    head: null,
    list: [],
    problem: null,
  });
  const [tick, setTick] = useState(0);
  const repo = pr?.repo ?? null;
  const head = pr?.head_oid ?? null;
  useEffect(() => {
    if (repo === null || head === null) return;
    let active = true;
    commands.prChecks(repo, head).then(
      (list) => active && setState({ head, list: sortChecks(list), problem: null }),
      (e: unknown) => active && setState({ head, list: [], problem: problemText(e) }),
    );
    return () => {
      active = false;
    };
  }, [repo, head, tick]);
  useEvent(events.changed, (c) => {
    if (pr !== null && c.entity === "PullRequests" && c.ids.includes(pr.node_id)) setTick((t) => t + 1);
  });
  // Checks of an older head are never shown for the new one.
  if (state.head !== head) return { list: [], problem: null };
  return { list: state.list, problem: state.problem };
}
