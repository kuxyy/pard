import type { InitialReadView } from "../ipc/bindings.ts";

/** True while some source was never fully read: the main screen then shows the initial read. */
export function initialReadRunning(reads: InitialReadView[]): boolean {
  return reads.some((r) => r.phase !== "Done");
}

/** How far one scope got, for people: `page 2 of 5 · 200 items`, `waiting`, `done · 250 items`. */
export function initialReadText(read: InitialReadView): string {
  const items = `${read.items} ${read.items === 1 ? "item" : "items"}`;
  switch (read.phase) {
    case "Waiting":
      return "waiting";
    case "Done":
      return read.pages > 0 ? `done · ${items}` : "done";
    case "Reading": {
      if (read.pages === 0) return "starting";
      const total = read.pages_total ?? null;
      const page = total === null ? `page ${read.pages}` : `page ${read.pages} of ${total}`;
      return `${page} · ${items}`;
    }
  }
}

/** The share read, 0 to 100, when the number of pages is known; `null` otherwise. */
export function initialReadPercent(read: InitialReadView): number | null {
  if (read.phase === "Done") return 100;
  if (read.phase === "Waiting") return 0;
  const total = read.pages_total ?? null;
  if (total === null || total === 0) return null;
  return Math.min(100, Math.round((read.pages / total) * 100));
}

/**
 * How far the whole first read got, 0 to 100: the mean of the scopes whose share is known, or
 * `null` when none is.
 */
export function overallReadPercent(reads: InitialReadView[]): number | null {
  const known = reads.map(initialReadPercent).filter((percent) => percent !== null);
  if (known.length === 0) return null;
  return Math.round(known.reduce((sum, percent) => sum + percent, 0) / known.length);
}
