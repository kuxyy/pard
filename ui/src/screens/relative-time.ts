// Deterministic relative timestamps and duration formatters shared by Issues, PRs, Actions and Inbox.

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"] as const;

const SEC = 1_000;
const MIN = 60 * SEC;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;
const WEEK = 7 * DAY;
const MONTH = 30 * DAY;
const YEAR = 365 * DAY;

function toMs(value: Date | number): number {
  return typeof value === "number" ? value : value.getTime();
}

/** Compact age for tight lists such as PR reviews (`9s`, `52m`, `3h`, `2d`, `Dec 9`). */
export function compactRelativeTime(iso: string, now: Date | number): string {
  const at = Date.parse(iso);
  if (Number.isNaN(at)) return "";
  const nowMs = toMs(now);
  const diff = Math.max(0, nowMs - at);
  if (diff < MIN) return `${Math.max(1, Math.floor(diff / SEC))}s`;
  if (diff < HOUR) return `${Math.floor(diff / MIN)}m`;
  if (diff < DAY) return `${Math.floor(diff / HOUR)}h`;
  if (diff < WEEK) return `${Math.floor(diff / DAY)}d`;
  const d = new Date(at);
  const current = new Date(nowMs);
  const base = `${MONTHS[d.getUTCMonth()]} ${d.getUTCDate()}`;
  return d.getUTCFullYear() === current.getUTCFullYear() ? base : `${base}, ${d.getUTCFullYear()}`;
}

/** GitHub-style relative age (`just now`, `12 minutes ago`, `1 hour ago`, `2 weeks ago`). */
export function verboseRelativeTime(iso: string, now: Date | number): string {
  const at = Date.parse(iso);
  if (Number.isNaN(at)) return "";
  const diff = Math.max(0, toMs(now) - at);
  if (diff < MIN) return "just now";
  if (diff < HOUR) {
    const n = Math.floor(diff / MIN);
    return n === 1 ? "1 minute ago" : `${n} minutes ago`;
  }
  if (diff < DAY) {
    const n = Math.floor(diff / HOUR);
    return n === 1 ? "1 hour ago" : `${n} hours ago`;
  }
  if (diff < WEEK) {
    const n = Math.floor(diff / DAY);
    return n === 1 ? "1 day ago" : `${n} days ago`;
  }
  if (diff < MONTH) {
    const n = Math.floor(diff / WEEK);
    return n === 1 ? "1 week ago" : `${n} weeks ago`;
  }
  if (diff < YEAR) {
    const n = Math.floor(diff / MONTH);
    return n === 1 ? "1 month ago" : `${n} months ago`;
  }
  const n = Math.floor(diff / YEAR);
  return n === 1 ? "1 year ago" : `${n} years ago`;
}

/** Actions list timestamp: recent runs show `12 minutes ago`, same day shows `Today at 5:08 PM`, older shows `Dec 12, 5:46 PM`. */
export function formatRunTimestamp(iso: string, now: Date | number, timeZone?: string): string {
  const at = Date.parse(iso);
  if (Number.isNaN(at)) return "";
  const nowMs = toMs(now);
  const diff = Math.max(0, nowMs - at);
  if (diff < HOUR) return verboseRelativeTime(iso, nowMs);

  const date = new Date(at);
  const ref = new Date(nowMs);
  const dayKey = (d: Date) =>
    new Intl.DateTimeFormat("en-US", { year: "numeric", month: "2-digit", day: "2-digit", timeZone }).format(d);
  const timeText = new Intl.DateTimeFormat("en-US", {
    hour: "numeric",
    minute: "2-digit",
    hour12: true,
    timeZone,
  }).format(date);

  if (dayKey(date) === dayKey(ref)) return `Today at ${timeText}`;
  const yesterday = new Date(nowMs - DAY);
  if (dayKey(date) === dayKey(yesterday)) return `Yesterday at ${timeText}`;

  const yearFmt = new Intl.DateTimeFormat("en-US", { year: "numeric", timeZone });
  const sameYear = yearFmt.format(date) === yearFmt.format(ref);
  const dateText = new Intl.DateTimeFormat("en-US", {
    month: "short",
    day: "numeric",
    ...(sameYear ? {} : { year: "numeric" }),
    timeZone,
  }).format(date);
  return `${dateText}, ${timeText}`;
}

/** Formats a duration in milliseconds as `0s`, `35s`, `2m`, `16m 42s`, or `1h 5m`. */
export function formatDuration(ms: number | null): string {
  if (ms === null || !Number.isFinite(ms)) return "—";
  const totalSeconds = Math.max(0, Math.floor(ms / SEC));
  if (totalSeconds < 60) return `${totalSeconds}s`;
  const totalMinutes = Math.floor(totalSeconds / 60);
  const seconds = totalSeconds % 60;
  if (totalMinutes < 60) return seconds === 0 ? `${totalMinutes}m` : `${totalMinutes}m ${seconds}s`;
  const hours = Math.floor(totalMinutes / 60);
  const minutes = totalMinutes % 60;
  return minutes === 0 ? `${hours}h` : `${hours}h ${minutes}m`;
}

/** Duration between ISO timestamps for a job or step (`1s`, `35s`, `2m`, `5m`), or empty before start. */
export function formatStepDuration(
  startedAt: string | null | undefined,
  completedAt: string | null | undefined,
  nowMs?: number,
): string {
  if (!startedAt) return "";
  const start = Date.parse(startedAt);
  if (Number.isNaN(start)) return "";
  const end = completedAt ? Date.parse(completedAt) : nowMs;
  if (end === undefined || Number.isNaN(end)) return "";
  return formatDuration(Math.max(0, end - start));
}
