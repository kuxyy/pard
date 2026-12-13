// The Inbox screen's rules that do not need the DOM: which rows show, where focus goes when a row
// leaves, what opening a row does, the snooze choices and the optimistic changes (docs/roadmap/08-inbox.md).

import type { InboxTargetView_Serialize, InboxVisibilityView } from "../ipc/bindings.ts";
import { issueByKey, prByKey, type InboxItem, type Store } from "../store/store.ts";

/** Every Inbox row, newest first, then by key (the engine's order). */
export function inboxRows(store: Store): InboxItem[] {
  return [...store.inbox.values()].sort(newestFirst);
}

function newestFirst(a: InboxItem, b: InboxItem): number {
  if (a.event_time !== b.event_time) return a.event_time < b.event_time ? 1 : -1;
  return a.key < b.key ? -1 : a.key > b.key ? 1 : 0;
}

/** The rows the list shows: visible ones, or with `hidden` the snoozed and muted ones (for undo). */
export function shownRows(store: Store, hidden: boolean): InboxItem[] {
  return inboxRows(store).filter((item) => (item.visibility.kind === "Visible") !== hidden);
}

/** Unread visible rows: the count next to the Inbox's name. */
export function unreadCount(store: Store): number {
  let count = 0;
  for (const item of store.inbox.values()) {
    if (item.unread && item.visibility.kind === "Visible") count += 1;
  }
  return count;
}

/**
 * Where focus goes when the rows `leaving` disappear from `rows`: the next row that stays after
 * `focused`, then the previous one; `null` when none stays (the empty state).
 */
export function focusAfter(rows: readonly InboxItem[], focused: string, leaving: ReadonlySet<string>): string | null {
  const at = rows.findIndex((row) => row.key === focused);
  if (at < 0) return rows.find((row) => !leaving.has(row.key))?.key ?? null;
  for (let i = at + 1; i < rows.length; i += 1) {
    const row = rows[i];
    if (row !== undefined && !leaving.has(row.key)) return row.key;
  }
  for (let i = at - 1; i >= 0; i -= 1) {
    const row = rows[i];
    if (row !== undefined && !leaving.has(row.key)) return row.key;
  }
  return null;
}

/** The keys of every row that shares `stateKey`: snooze and mute apply to all of them. */
export function rowsOfStateKey(store: Store, stateKey: string): Set<string> {
  const keys = new Set<string>();
  for (const item of store.inbox.values()) {
    if (item.state_key === stateKey) keys.add(item.key);
  }
  return keys;
}

/**
 * What opening a row does: the issue, pull request (on its checks for a check alert), run
 * attempt or release to open, or why nothing opens (focus stays on the row).
 */
export type Opening =
  | { kind: "issue"; key: string }
  | { kind: "pr"; key: string; checks: boolean }
  | { kind: "run"; repo: string; runKey: string; attempt: number }
  | { kind: "release"; repo: string; releaseId: string }
  | { kind: "unavailable"; text: string };

/** Opens a row by its typed target, when the store holds what it points at. */
export function openTarget(store: Store, item: InboxItem): Opening {
  const target = item.target;
  if (target === null) return { kind: "unavailable", text: "This item has nothing to open in pard." };
  if (target.kind === "Issue") {
    const key = `${target.repo}#${target.number}`;
    return issueByKey(store, key) === undefined
      ? { kind: "unavailable", text: `${key} is not in your chosen sources.` }
      : { kind: "issue", key };
  }
  if (target.kind === "PullRequest" || target.kind === "PullRequestChecks") {
    const key = `${target.repo}#${target.number}`;
    return prByKey(store, key) === undefined
      ? { kind: "unavailable", text: `${targetName(target)} is not in your chosen sources.` }
      : { kind: "pr", key, checks: target.kind === "PullRequestChecks" };
  }
  if (target.kind === "RunAttempt") {
    const runKey = `${target.repo}:${target.run_id}`;
    return store.actionsRuns.has(runKey)
      ? { kind: "run", repo: target.repo, runKey, attempt: target.attempt }
      : { kind: "unavailable", text: `${targetName(target)} is not in your chosen sources.` };
  }
  if (target.kind === "Release") {
    return store.releases.has(target.release_id)
      ? { kind: "release", repo: target.repo, releaseId: target.release_id }
      : { kind: "unavailable", text: `${targetName(target)} is not in your chosen sources.` };
  }
  return { kind: "unavailable", text: "This item has nothing to open in pard." };
}

/** How a target is named for people: `owner/name#12`, a run, a release. */
export function targetName(target: InboxTargetView_Serialize): string {
  switch (target.kind) {
    case "Issue":
    case "PullRequest":
      return `${target.repo}#${target.number}`;
    case "PullRequestChecks":
      return `Checks of ${target.repo}#${target.number}`;
    case "RunAttempt":
      return `Run ${target.run_id} (attempt ${target.attempt}) of ${target.repo}`;
    case "Release":
      return `Release ${target.tag_name} of ${target.repo}`;
  }
}

/** Why a row is in the Inbox, for people. */
export function reasonLabel(reason: string): string {
  return REASONS[reason] ?? reason.replaceAll("_", " ");
}

const REASONS: Record<string, string> = {
  mention: "Mentioned",
  team_mention: "Team mentioned",
  review_requested: "Review requested",
  review_received: "Review received",
  agent_pr_opened: "Agent opened a PR",
  check_failed: "Check failed",
  run_failed: "Run failed",
  run_stuck: "Run stuck",
  release_draft: "Draft release",
  assign: "Assigned",
  author: "Author",
  comment: "Comment",
  ci_activity: "CI activity",
  state_change: "State changed",
  subscribed: "Subscribed",
  manual: "Subscribed",
};

/** A choice in the snooze menu: its name and the UTC deadline, in ms. */
export interface SnoozeChoice {
  label: string;
  untilMs: number;
}

const HOUR_MS = 60 * 60 * 1000;

/** In one hour, tomorrow at 9:00 and next Monday at 9:00 from `nowMs` (now), in the local time zone. */
export function snoozeChoices(nowMs: number = Date.now()): SnoozeChoice[] {
  const tomorrow = new Date(nowMs);
  tomorrow.setDate(tomorrow.getDate() + 1);
  tomorrow.setHours(9, 0, 0, 0);
  const monday = new Date(nowMs);
  const daysToMonday = ((8 - monday.getDay()) % 7) || 7;
  monday.setDate(monday.getDate() + daysToMonday);
  monday.setHours(9, 0, 0, 0);
  return [
    { label: "In 1 hour", untilMs: nowMs + HOUR_MS },
    { label: "Tomorrow, 9:00", untilMs: tomorrow.getTime() },
    { label: "Next Monday, 9:00", untilMs: monday.getTime() },
  ];
}

/** The store with row `key` read: shown at once while the engine queues it (ADR-0005). */
export function withRead(store: Store, key: string): Store {
  const item = store.inbox.get(key);
  if (item === undefined || !item.unread) return store;
  const inbox = new Map(store.inbox);
  inbox.set(key, { ...item, unread: false });
  return { ...store, inbox };
}

/** The store with every row of `stateKey` given `visibility`: a snooze, a mute or their undo. */
export function withVisibility(store: Store, stateKey: string, visibility: InboxVisibilityView): Store {
  let inbox: Map<string, InboxItem> | null = null;
  for (const item of store.inbox.values()) {
    if (item.state_key !== stateKey) continue;
    inbox ??= new Map(store.inbox);
    inbox.set(item.key, { ...item, visibility });
  }
  return inbox === null ? store : { ...store, inbox };
}

/** What a hidden row says about why it is hidden. */
export function visibilityText(visibility: InboxVisibilityView, now: Date): string | null {
  switch (visibility.kind) {
    case "Visible":
      return null;
    case "Muted":
      return "Muted";
    case "Snoozed":
      return `Snoozed until ${untilText(visibility.until, now)}`;
  }
}

function untilText(iso: string, now: Date): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  const sameDay = date.toDateString() === now.toDateString();
  const time = date.toLocaleTimeString("en", { hour: "numeric", minute: "2-digit" });
  return sameDay ? time : `${date.toLocaleDateString("en", { month: "short", day: "numeric" })}, ${time}`;
}

/** What a queued read says while it is not settled, or why GitHub refused it. */
export function writeText(item: InboxItem): string | null {
  const write = item.write;
  if (write === null) return null;
  switch (write.state) {
    case "Pending":
      return "Marking read…";
    case "Retrying":
      return `Retrying: ${write.error}`;
    case "Rejected":
      return `Not marked read: ${write.reason}`;
  }
}
