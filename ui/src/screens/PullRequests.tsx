import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { commands } from "../ipc/bindings.ts";
import { CheckIcon } from "../icons/CheckIcon.tsx";
import { ChevronIcon, PrStateIcon } from "../icons/GitHubIcons.tsx";
import { isTyping } from "../shortcuts/go.ts";
import { FilterChips, FilterMenu } from "./FilterMenu.tsx";
import { issueById, prByKey, prKey, type PullRequest, type Store } from "../store/store.ts";
import { ContextMenu, type ContextMenuRequest } from "./ContextMenu.tsx";
import { menuAt } from "./context-menu.ts";
import { anchorOf, FieldNote, type Anchor } from "./FieldMenu.tsx";
import { prMenu } from "./pr-menu.ts";
import { problemText } from "../ipc/use-event.ts";
import { EmptyState } from "./EmptyState.tsx";
import { PrDetail } from "./PrDetail.tsx";
import { closingIssues, suggestedReviewers } from "./pr-detail.ts";
import {
  agentLogins,
  checkSummary,
  expandedByDefault,
  filterChoices,
  groupPullRequests,
  NO_PR_FILTERS,
  prIconState,
  rowOrder,
  type AuthorClass,
  type PrFilters,
  type PrListGroup,
} from "./pr-list.ts";
import { compactRelativeTime } from "./relative-time.ts";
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
  /** The open PR, by key `owner/name#12`, or `null` when the list has the keys. */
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
/** How often the rows' ages move on. */
const AGE_TICK_MS = 30_000;

/**
 * The PR list on the left, grouped by state (docs/prd.md › Screens), and the detail of the open
 * PR on the right; while the list has the keys, the right pane shows the focused row. `J`/`K`
 * and the arrows move the focus, `Enter` opens, `/` filters, `Esc` goes back to the list.
 * Merged and closed PRs wait in collapsed groups at the end.
 */
export function PullRequests({ store, loaded, viewer, open, onOpen: openKey, onClose, onOpenIssue, keysOff, focusChecks = false }: Props) {
  // The PR this list opened last: any other open PR came from another screen (the Inbox, the
  // palette, an issue) and stays shown whatever the filters keep.
  const [openedHere, setOpenedHere] = useState<string | null>(null);
  const onOpen = (key: string) => {
    setOpenedHere(key);
    openKey(key);
  };
  const [filters, setFilters] = useState<PrFilters>(NO_PR_FILTERS);
  // Groups the viewer opened or closed; the rest keep `expandedByDefault`.
  const [toggled, setToggled] = useState<ReadonlyMap<PrListGroup, boolean>>(new Map());
  const expanded = (group: PrListGroup) => toggled.get(group) ?? expandedByDefault(group);
  const prs = store.pullRequests;
  const agents = useMemo(() => agentLogins(prs.values()), [prs]);
  const groups = useMemo(() => groupPullRequests(prs.values(), filters, viewer, agents), [prs, filters, viewer, agents]);
  const order = useMemo(
    () => rowOrder(groups, (g) => toggled.get(g) ?? expandedByDefault(g)),
    [groups, toggled],
  );
  const choices = useMemo(() => filterChoices(prs.values()), [prs]);
  const now = useNow();
  // The focused row and where it was, so a row that leaves gives the focus to the one after it.
  const [focus, setFocus] = useState<{ key: string; index: number } | null>(null);
  const rows = useRef<HTMLDivElement>(null);
  const [menu, setMenu] = useState<ContextMenuRequest | null>(null);
  const [note, setNote] = useState<{ text: string; anchor: Anchor } | null>(null);
  // The pull request whose detail should open its reviewer popover, asked from its row's menu.
  const [reviewerFor, setReviewerFor] = useState<string | null>(null);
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
  // The filters keep no pull request: the list says nothing and the right pane says so (Linear's
  // Reviews), never showing a PR the list opened before the filters left it out.
  const filteredOut = loaded && prs.size > 0 && groups.length === 0;
  const openedElsewhere = open !== null && open !== openedHere;
  // The open PR's text is in the editor: a filter must not take it away.
  const [editingText, setEditingText] = useState(false);
  // Why there is no row to show, or null.
  const listEmpty =
    groups.length > 0 ? null : !loaded ? (
      <EmptyState title="Loading pull requests" text="Reading the local copy of your sources." />
    ) : prs.size === 0 ? (
      <EmptyState title="No pull requests" text="The chosen repositories have no pull requests read yet." />
    ) : (
      <EmptyState title="No matching pull requests" text="No pull request passes the filters." />
    );
  // The right pane: the open PR, or the focused row while the list has the keys.
  const shownPr =
    filteredOut && !openedElsewhere && !editingText
      ? undefined
      : (openPr ?? (open === null && focusKey !== null ? prByKey(store, focusKey) : undefined));
  const reviewerChoices = useMemo(
    () => (shownPr === undefined ? [] : suggestedReviewers(shownPr, prs.values(), store.issues.values())),
    [shownPr, prs, store.issues],
  );

  // The engine refreshes the head checks of the open PRs on screen, and knows which authors are agents.
  const visibleKey = order
    .filter((k) => prByKey(store, k)?.state === "open")
    .slice(0, VISIBLE_CHECKS)
    .join(" ");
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
    if (next === undefined) return;
    setFocused(next);
    // The list took the keys back from an open PR: the right pane follows the focus again.
    if (open !== null) onClose();
  };
  // The context menu of a row, at the pointer, or under the row when a key opened it.
  const openMenu = (pr: PullRequest, pointer: { x: number; y: number } | null) => {
    const key = prKey(pr);
    const element = document.getElementById(rowId(key));
    const failed = (e: unknown) => setNote({ text: problemText(e), anchor: anchorOf(element) });
    const view = { width: window.innerWidth, height: window.innerHeight };
    setFocused(key);
    rows.current?.focus();
    setMenu({
      label: key,
      ...menuAt(pointer, element?.getBoundingClientRect(), view),
      entries: prMenu(pr, {
        requestReviewer: () => {
          setReviewerFor(pr.node_id);
          onOpen(key);
        },
        openOnGithub: (url) => void commands.openOnGithub(url).catch(failed),
        copy: (text) => void commands.copyText(text).catch(failed),
      }),
    });
  };
  const closeMenu = useCallback(() => {
    setMenu(null);
    rows.current?.focus();
  }, []);
  const closeNote = useCallback(() => setNote(null), []);
  const reviewerAsked = useCallback(() => setReviewerFor(null), []);
  const toggle = (group: PrListGroup) => setToggled(new Map(toggled).set(group, !expanded(group)));
  // Under an open pull request, the detail has the keys.
  useHints("page", open === null ? [hint("search", "prs.search")] : []);
  const onKey = (e: KeyboardEvent) => {
    if (keysOff || isTyping(e.target)) return;
    if (pressed(e, "row.down")) move(1);
    else if (pressed(e, "row.up")) move(-1);
    else if (pressed(e, "row.open") && focusKey !== null) {
      // Keep the focus on this PR by key: it may change group while it is open.
      setFocused(focusKey);
      onOpen(focusKey);
    }
    else if (pressed(e, "prs.search")) search.current?.focus();
    else if (pressed(e, "list.menu") && focusKey !== null) {
      const focused = prByKey(store, focusKey);
      if (focused !== undefined) openMenu(focused, null);
    }
    else return;
    e.preventDefault();
  };

  const filterFields = [
    {
      id: "repo",
      label: "Repository",
      name: "Repository",
      value: filters.repo,
      any: "All repositories",
      options: choices.repos.map((r) => ({ value: r, label: r })),
      chip: filters.repo === null ? null : `Repository: ${filters.repo}`,
    },
    {
      id: "label",
      label: "Label",
      name: "Label",
      value: filters.label,
      any: "All labels",
      options: choices.labels.map((l) => ({ value: l, label: l })),
      chip: filters.label === null ? null : `Label: ${filters.label}`,
    },
  ];
  const setFilter = (id: string, value: string | null) => setFilters({ ...filters, [id === "repo" ? "repo" : "label"]: value });

  return (
    <div className={open === null ? "pr-screen" : "pr-screen has-open"}>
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
        <div className="segmented pr-authors" role="radiogroup" aria-label="Author">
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
        <div className="filters-chips">
          <FilterChips fields={filterFields} onSet={setFilter} />
        </div>
        <div className="filters-actions">
          <FilterMenu fields={filterFields} onSet={setFilter} onClear={() => setFilters({ ...filters, repo: null, label: null })} />
        </div>
      </div>
      <div className="pr-list">
        <div
          className="pr-rows"
          ref={rows}
          tabIndex={0}
          role="listbox"
          aria-label="Pull requests"
          aria-activedescendant={focusKey === null ? undefined : rowId(focusKey)}
          onKeyDown={onKey}
        >
          {listEmpty !== null ? (
            // Said in the right pane; here only when the list is the one pane shown (narrow).
            <div className="pr-rows-empty">{listEmpty}</div>
          ) : (
            groups.map((g) => {
              const isOpen = expanded(g.group);
              return (
                <div key={g.group} role="group" aria-label={g.title} className="pr-group">
                  <button
                    type="button"
                    className="pr-group-header hoverable"
                    aria-expanded={isOpen}
                    tabIndex={-1}
                    onClick={() => toggle(g.group)}
                  >
                    <span className="group-name">{g.title}</span>
                    <span className="group-count num">{g.prs.length}</span>
                    <ChevronIcon direction={isOpen ? "down" : "right"} size={14} className="pr-group-chevron" />
                  </button>
                  {isOpen &&
                    g.prs.map((pr) => {
                      const key = prKey(pr);
                      const checks = checkSummary(pr);
                      const state = prIconState(pr);
                      return (
                        <div
                          key={pr.node_id}
                          id={rowId(key)}
                          data-key={key}
                          role="option"
                          aria-selected={key === focusKey}
                          aria-label={`${key} ${pr.title}`}
                          className={`pr-row hoverable ${state}${key === focusKey ? " active" : ""}${shownPr?.node_id === pr.node_id ? " shown" : ""}`}
                          onClick={() => {
                            setFocused(key);
                            onOpen(key);
                          }}
                          onContextMenu={(e) => {
                            e.preventDefault();
                            openMenu(pr, { x: e.clientX, y: e.clientY });
                          }}
                        >
                          <PrStateIcon state={state} />
                          <Tooltip label={`${key} ${pr.title}`} truncated>
                            {(trigger) => (
                              <span className="pr-title" {...trigger}>
                                {pr.title}
                              </span>
                            )}
                          </Tooltip>
                          {checks.tone !== "none" && (
                            <Tooltip label={checks.text}>
                              {(trigger) => (
                                <span className={`pr-checks ${checks.tone}`} {...trigger}>
                                  <CheckIcon tone={checks.tone} />
                                  <span className="sr-only">{checks.text}</span>
                                </span>
                              )}
                            </Tooltip>
                          )}
                          <span className="pr-age">{compactRelativeTime(pr.updated_at, now)}</span>
                        </div>
                      );
                    })}
                </div>
              );
            })
          )}
        </div>
      </div>
      <div className="pr-pane pr-detail-pane">
        {shownPr !== undefined ? (
          <PrDetail
            key={shownPr.node_id}
            pr={shownPr}
            viewer={viewer}
            closes={closingIssues(shownPr, (id) => issueById(store, id))}
            active={openPr !== undefined}
            onActivate={() => onOpen(prKey(shownPr))}
            onBack={onClose}
            onOpenIssue={onOpenIssue}
            keysOff={keysOff}
            focusChecks={openPr !== undefined && focusChecks}
            reviewerChoices={reviewerChoices}
            addReviewer={openPr !== undefined && reviewerFor === shownPr.node_id}
            onAddingReviewer={reviewerAsked}
            onEditingChange={setEditingText}
          />
        ) : (
          (listEmpty ?? <EmptyState title="No pull request selected" text="Choose one in the list to see it here." />)
        )}
      </div>
      {note !== null && <FieldNote text={note.text} anchor={note.anchor} onClose={closeNote} />}
      <ContextMenu request={menu} onClose={closeMenu} />
    </div>
  );
}

function rowId(key: string): string {
  return `pr-row-${key.replace(/[^\w-]/g, "-")}`;
}

/** The time the rows' ages count from, moving on every `AGE_TICK_MS`. */
function useNow(): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), AGE_TICK_MS);
    return () => clearInterval(timer);
  }, []);
  return now;
}
