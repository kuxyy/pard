// The Inbox screen's rules that do not need the DOM: which rows show, where focus goes when a row
// leaves, what opening a row does, what each column shows, the snooze choices, the selection and
// the optimistic changes (docs/roadmap/08-inbox.md).

import type { InboxTargetView_Serialize, InboxVisibilityView } from "../ipc/bindings.ts";
import type { PrIconState } from "../icons/GitHubIcons.tsx";
import { issueByKey, prByKey, type InboxItem, type Store } from "../store/store.ts";
import type { CheckTone } from "./pr-list.ts";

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

/** Why a row is in the Inbox, in GitHub's lowercase words (`author`, `ci activity`). */
export function reasonLabel(reason: string): string {
  return REASONS[reason] ?? reason.replaceAll("_", " ");
}

const REASONS: Record<string, string> = {
  team_mention: "team mention",
  review_received: "review received",
  agent_pr_opened: "agent PR",
  check_failed: "check failed",
  run_failed: "run failed",
  run_stuck: "run stuck",
  release_draft: "draft release",
  state_change: "state change",
  manual: "subscribed",
};

/** The 16 px icon before a row's text: its subject's kind and state. */
export type SubjectIcon =
  | { kind: "pr"; state: PrIconState }
  | { kind: "issue"; state: "open" | "closed" }
  | { kind: "check"; tone: CheckTone }
  | { kind: "release" }
  | { kind: "other" };

/**
 * A row's subject icon, enriched from the store: a pull request's open, draft, merged or closed
 * state, an issue's state, a failed (or stuck) check or run, a release.
 */
export function subjectIcon(store: Store, item: InboxItem): SubjectIcon {
  const target = item.target;
  if (item.source === "PullRequestCheck" || target?.kind === "PullRequestChecks") return { kind: "check", tone: "failure" };
  if (item.source === "ActionsRun" || target?.kind === "RunAttempt") {
    const run = target?.kind === "RunAttempt" ? store.actionsRuns.get(`${target.repo}:${target.run_id}`) : undefined;
    if (item.reason === "run_stuck" && (run === undefined || run.status !== "completed")) return { kind: "check", tone: "queued" };
    return { kind: "check", tone: "failure" };
  }
  if (item.source === "ReleaseDraft" || target?.kind === "Release") return { kind: "release" };
  if (target?.kind === "PullRequest") {
    const pr = prByKey(store, `${target.repo}#${target.number}`);
    if (pr === undefined) return { kind: "pr", state: "open" };
    if (pr.state === "merged" || pr.merged_at !== null) return { kind: "pr", state: "merged" };
    if (pr.state === "closed") return { kind: "pr", state: "closed" };
    return { kind: "pr", state: pr.is_draft ? "draft" : "open" };
  }
  if (target?.kind === "Issue") {
    const issue = issueByKey(store, `${target.repo}#${target.number}`);
    return { kind: "issue", state: issue?.state === "Closed" ? "closed" : "open" };
  }
  if (item.reason === "ci_activity") {
    // GitHub's CheckSuite threads carry no URL; their title says how the run ended.
    if (/\b(succeeded|passed)\b/i.test(item.title)) return { kind: "check", tone: "success" };
    if (/\bcancell?ed\b/i.test(item.title)) return { kind: "check", tone: "skipped" };
    return { kind: "check", tone: "failure" };
  }
  return { kind: "other" };
}

/**
 * What follows the repository on a row's top line: `#12` for an issue or pull request,
 * `– CI #61` for a run, `– v1.0.0` for a release, then the alert's detail (`– test / unit`).
 */
export function subjectLine(store: Store, item: InboxItem): string {
  const target = item.target;
  const parts: string[] = [];
  if (target?.kind === "Issue" || target?.kind === "PullRequest" || target?.kind === "PullRequestChecks") {
    parts.push(`#${target.number}`);
  } else if (target?.kind === "RunAttempt") {
    const run = store.actionsRuns.get(`${target.repo}:${target.run_id}`);
    const name = run?.workflow_name ?? "Run";
    const number = run?.run_number ?? null;
    parts.push(`– ${name} #${number ?? target.run_id}`);
  } else if (target?.kind === "Release") {
    parts.push(`– ${target.tag_name}`);
  } else if (item.reason === "ci_activity") {
    parts.push("– CI");
  }
  if (item.detail !== null && item.detail !== "") parts.push(`– ${item.detail}`);
  return parts.join(" ");
}

/** A person on a row's avatar column. */
export interface Participant {
  login: string;
  avatar_url: string;
}

/**
 * Up to 3 people of a row's subject, from the store (GitHub's notifications name nobody): a pull
 * request's author and requested reviewers, an issue's assignees, a run's actor. Empty when the
 * store does not hold the subject.
 */
export function participants(store: Store, item: InboxItem): Participant[] {
  const target = item.target;
  const people: Participant[] = [];
  if (target?.kind === "PullRequest" || target?.kind === "PullRequestChecks") {
    const pr = prByKey(store, `${target.repo}#${target.number}`);
    if (pr !== undefined) {
      people.push({ login: pr.author.login, avatar_url: pr.author.avatar_url });
      for (const reviewer of pr.requested_reviewers) {
        if (!reviewer.is_team) people.push({ login: reviewer.login, avatar_url: reviewer.avatar_url });
      }
    }
  } else if (target?.kind === "Issue") {
    const issue = issueByKey(store, `${target.repo}#${target.number}`);
    if (issue !== undefined) people.push(...issue.assignees);
  } else if (target?.kind === "RunAttempt") {
    const run = store.actionsRuns.get(`${target.repo}:${target.run_id}`);
    if (run !== undefined && run.actor_login !== "") people.push({ login: run.actor_login, avatar_url: run.actor_avatar_url });
  }
  const unique = new Map<string, Participant>();
  for (const person of people) if (!unique.has(person.login)) unique.set(person.login, person);
  return [...unique.values()].slice(0, 3);
}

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

/** The store without rows `keys`: marked done, they leave the Inbox at once (ADR-0005). */
export function withDone(store: Store, keys: Iterable<string>): Store {
  let inbox: Map<string, InboxItem> | null = null;
  for (const key of keys) {
    if (!store.inbox.has(key)) continue;
    inbox ??= new Map(store.inbox);
    inbox.delete(key);
  }
  return inbox === null ? store : { ...store, inbox };
}

/** The rows an action applies to: the checked ones, in list order, else the focused one. */
export function actedOn(rows: readonly InboxItem[], selected: ReadonlySet<string>, focused: InboxItem | undefined): InboxItem[] {
  if (selected.size > 0) return rows.filter((row) => selected.has(row.key));
  return focused === undefined ? [] : [focused];
}

/** `selected` with `key` checked or unchecked. */
export function toggled(selected: ReadonlySet<string>, key: string): Set<string> {
  const next = new Set(selected);
  if (!next.delete(key)) next.add(key);
  return next;
}

/** The checked keys still shown in `rows`: a row that left (done, snoozed, fetched away) is unchecked. */
export function keptSelection(selected: ReadonlySet<string>, rows: readonly InboxItem[]): ReadonlySet<string> {
  if (selected.size === 0) return selected;
  const kept = new Set(rows.filter((row) => selected.has(row.key)).map((row) => row.key));
  return kept.size === selected.size ? selected : kept;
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

/** What a queued read says while it is not settled, or why GitHub refused it or a done. */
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
    case "DoneRejected":
      return `Not marked done: ${write.reason}`;
  }
}
