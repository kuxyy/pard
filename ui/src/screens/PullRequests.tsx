import { useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { commands } from "../ipc/bindings.ts";
import { CheckIcon } from "../icons/CheckIcon.tsx";
import { isTyping } from "../shortcuts/go.ts";
import { issueById, prByKey, prKey, type Store } from "../store/store.ts";
import { EmptyState } from "./EmptyState.tsx";
import { PrDetail } from "./PrDetail.tsx";
import { closingIssues } from "./pr-detail.ts";
import {
  agentLogins,
  checkSummary,
  filterChoices,
  groupPullRequests,
  NO_PR_FILTERS,
  reviewSummary,
  rowOrder,
  type AuthorClass,
  type PrFilters,
} from "./pr-list.ts";
import { Tooltip } from "./Tooltip.tsx";
import "./PullRequests.css";
import { useHints } from "../shortcuts/Keys.tsx";
import { hint } from "../shortcuts/hint-store.ts";
import { pressed } from "../shortcuts/registry.ts";

interface Props {
  store: Store;
  loaded: boolean;
  /** The signed-in login, for "Mine" and the review rules; `null` until known. */
  viewer: string | null;
  /** The open PR, by key `owner/name#12`, or `null` for the list. */
  open: string | null;
  onOpen: (key: string) => void;
  onClose: () => void;
  /** Opens an issue the open PR closes. */
  onOpenIssue: (nodeId: string) => void;
  /** Another screen (a menu, the palette) has the keys. */
  keysOff: boolean;
  /** The open PR lands on its checks (an Inbox check alert opened it). */
  focusChecks?: boolean;
}

const AUTHORS: readonly { value: AuthorClass | null; label: string }[] = [
  { value: null, label: "Everyone" },
  { value: "viewer", label: "Mine" },
  { value: "agent", label: "Agents" },
  { value: "other", label: "Others" },
];

/** How many of the visible open PRs get their head checks refreshed each minute while focused. */
const VISIBLE_CHECKS = 40;

/**
 * The PR list, grouped by state (docs/prd.md › Screens), with the detail over it when a PR is
 * open. `J`/`K` and the arrows move the focus, `Enter` opens, `/` filters, `Esc` goes back.
 */
export function PullRequests({ store, loaded, viewer, open, onOpen, onClose, onOpenIssue, keysOff, focusChecks = false }: Props) {
  const [filters, setFilters] = useState<PrFilters>(NO_PR_FILTERS);
  const prs = store.pullRequests;
  const agents = useMemo(() => agentLogins(prs.values()), [prs]);
  const groups = useMemo(() => groupPullRequests(prs.values(), filters, viewer, agents), [prs, filters, viewer, agents]);
  const order = useMemo(() => rowOrder(groups), [groups]);
  const choices = useMemo(() => filterChoices(prs.values()), [prs]);
  // The focused row and where it was, so a row that leaves gives the focus to the one after it.
  const [focus, setFocus] = useState<{ key: string; index: number } | null>(null);
  const rows = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const openPr = open === null ? undefined : prByKey(store, open);
  // The open PR left the chosen sources: back to the list.
  const gone = open !== null && loaded && openPr === undefined;
  useEffect(() => {
    if (gone) onClose();
  }, [gone, onClose]);

  // The focused row left the list (merged, closed, filtered out): the row that took its place.
  const focusKey =
    focus !== null && order.includes(focus.key)
      ? focus.key
      : (order[Math.min(focus?.index ?? 0, order.length - 1)] ?? null);
  const setFocused = (key: string) => setFocus({ key, index: order.indexOf(key) });

  // The engine refreshes the head checks of what is on screen, and knows which authors are agents.
  const visibleKey = order.slice(0, VISIBLE_CHECKS).join(" ");
  useEffect(() => {
    const ids = visibleKey === "" ? [] : visibleKey.split(" ").flatMap((k) => prByKey(store, k)?.node_id ?? []);
    if (openPr !== undefined && !ids.includes(openPr.node_id)) ids.push(openPr.node_id);
    commands.setVisiblePrs(ids).catch(() => {});
    // `store` is read for the ids of the keys only; the keys are what changes the request.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [visibleKey, openPr?.node_id]);
  const agentsKey = agents.join(" ");
  useEffect(() => {
    commands.setKnownAgents(agentsKey === "" ? [] : agentsKey.split(" ")).catch(() => {});
  }, [agentsKey]);

  // Back from the detail: the list has the keys again, on the row that was open.
  const wasOpen = useRef(open);
  useLayoutEffect(() => {
    if (wasOpen.current !== null && open === null) rows.current?.focus();
    wasOpen.current = open;
  }, [open]);
  useLayoutEffect(() => {
    if (open === null && !keysOff) rows.current?.focus();
    // Only on mount: later the focus follows the keys.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useLayoutEffect(() => {
    if (focusKey === null) return;
    rows.current?.querySelector(`[data-key="${CSS.escape(focusKey)}"]`)?.scrollIntoView({ block: "nearest" });
  }, [focusKey]);

  const move = (step: number) => {
    if (order.length === 0) return;
    const at = focusKey === null ? -1 : order.indexOf(focusKey);
    const next = order[Math.max(0, Math.min(order.length - 1, at + step))];
    if (next !== undefined) setFocused(next);
  };
  // Under an open pull request, the detail has the keys.
  useHints("page", open === null ? [hint("search", "prs.search")] : []);
  const onKey = (e: KeyboardEvent) => {
    if (keysOff || open !== null || isTyping(e.target)) return;
    if (pressed(e, "row.down")) move(1);
    else if (pressed(e, "row.up")) move(-1);
    else if (pressed(e, "row.open") && focusKey !== null) {
      // Keep the focus on this PR by key: it may change group while it is open.
      setFocused(focusKey);
      onOpen(focusKey);
    }
    else if (pressed(e, "prs.search")) search.current?.focus();
    else return;
    e.preventDefault();
  };

  return (
    <div className="pr-screen">
      <div className={open === null ? "pr-list" : "pr-list covered"}>
        <div className="filters pr-filters" role="search">
          <label className="search filter-text">
            <input
              ref={search}
              className="field"
              type="search"
              aria-label="Filter pull requests"
              placeholder="Filter"
              value={filters.text}
              onChange={(e) => setFilters({ ...filters, text: e.target.value })}
              onKeyDown={(e) => {
                if (pressed(e, "field.leave", "field.submit", "field.down")) {
                  e.preventDefault();
                  const escape = pressed(e, "field.leave");
                  if (escape && filters.text !== "") setFilters({ ...filters, text: "" });
                  if (!escape || filters.text === "") rows.current?.focus();
                }
              }}
            />
          </label>
          <div className="segmented" role="radiogroup" aria-label="Author">
            {AUTHORS.map((a) => (
              <button
                key={a.label}
                type="button"
                role="radio"
                aria-checked={filters.author === a.value}
                className={filters.author === a.value ? "segment on" : "segment"}
                onClick={() => setFilters({ ...filters, author: a.value })}
              >
                {a.label}
              </button>
            ))}
          </div>
          <select
            className="field filter-menu"
            aria-label="Repository"
            value={filters.repo ?? ""}
            onChange={(e) => setFilters({ ...filters, repo: e.target.value === "" ? null : e.target.value })}
          >
            <option value="">All repositories</option>
            {choices.repos.map((r) => (
              <option key={r} value={r}>
                {r}
              </option>
            ))}
          </select>
          <select
            className="field filter-menu"
            aria-label="Label"
            value={filters.label ?? ""}
            onChange={(e) => setFilters({ ...filters, label: e.target.value === "" ? null : e.target.value })}
          >
            <option value="">All labels</option>
            {choices.labels.map((l) => (
              <option key={l} value={l}>
                {l}
              </option>
            ))}
          </select>
        </div>
        <div
          className="pr-rows"
          ref={rows}
          tabIndex={0}
          role="listbox"
          aria-label="Pull requests"
          aria-activedescendant={focusKey === null ? undefined : rowId(focusKey)}
          onKeyDown={onKey}
        >
          {order.length === 0 ? (
            !loaded ? (
              <EmptyState title="Loading pull requests" text="Reading the local copy of your sources." />
            ) : prs.size === 0 ? (
              <EmptyState title="No pull requests" text="The chosen repositories have no pull requests read yet." />
            ) : (
              <EmptyState title="No matching pull requests" text="No open pull request passes the filters." />
            )
          ) : (
            groups.map((g) => (
              <div key={g.group} role="group" aria-label={g.title} className="pr-group">
                <div className="group-header pr-group-header">
                  <span className="group-name">{g.title}</span>
                  <span className="group-count">{g.prs.length}</span>
                </div>
                {g.prs.map((pr) => {
                  const key = prKey(pr);
                  const checks = checkSummary(pr);
                  return (
                    <div
                      key={pr.node_id}
                      id={rowId(key)}
                      data-key={key}
                      role="option"
                      aria-selected={key === focusKey}
                      aria-label={`${key} ${pr.title}`}
                      className={key === focusKey ? "pr-row active" : "pr-row"}
                      onClick={() => {
                        setFocused(key);
                        onOpen(key);
                      }}
                    >
                      <span className="mono secondary pr-number">#{pr.number}</span>
                      <Tooltip label={pr.title} truncated>
                        {(trigger) => (
                          <span className="pr-title" {...trigger}>{pr.title}</span>
                        )}
                      </Tooltip>
                      <span className="secondary pr-repo">{pr.repo}</span>
                      <span className="secondary pr-author">{pr.author.login}</span>
                      <Tooltip label={checks.text}>
                        {(trigger) => (
                          <span className={`pr-checks ${checks.tone}`} {...trigger}>
                            <CheckIcon tone={checks.tone} />
                            <span className="sr-only">{checks.text}</span>
                          </span>
                        )}
                      </Tooltip>
                      <span className="secondary pr-reviews">{reviewSummary(pr)}</span>
                    </div>
                  );
                })}
              </div>
            ))
          )}
        </div>
      </div>
      {openPr !== undefined && (
        <PrDetail
          key={openPr.node_id}
          pr={openPr}
          viewer={viewer}
          closes={closingIssues(openPr, (id) => issueById(store, id))}
          onBack={onClose}
          onOpenIssue={onOpenIssue}
          keysOff={keysOff}
          focusChecks={focusChecks}
        />
      )}
    </div>
  );
}

function rowId(key: string): string {
  return `pr-row-${key.replace(/[^\w-]/g, "-")}`;
}
