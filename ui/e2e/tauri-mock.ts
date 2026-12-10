import type { Page } from "@playwright/test";

/** An answer that makes the command fail: `commands.*` reject with this message. */
export interface Failure {
  $error: string;
}

export function failure(message: string): Failure {
  return { $error: message };
}

/** What the preference commands answer when a test does not say. */
const PREFERENCE_DEFAULTS: Record<string, unknown> = { priority_icons: "Lines", set_priority_icons: null };

/** One command call the page made, with its arguments. */
export interface Call {
  cmd: string;
  args: unknown;
}

/** What the mock keeps in the page, at `window.__pardMock`. */
interface MockState {
  answers: Record<string, unknown>;
  calls: Call[];
  /** When each command last answered, in `performance.now()` time: to time what follows. */
  answeredAt: Record<string, number>;
  emit: (event: string, payload: unknown) => void;
}

declare global {
  interface Window {
    __pardMock: MockState;
  }
}

/**
 * Replaces the Tauri IPC in the page: `commands.*` in src/ipc/bindings.ts end in
 * `window.__TAURI_INTERNALS__.invoke`, and `events.*.listen` in `plugin:event|listen` with a
 * callback registered through `transformCallback`. Each test says what every command answers
 * (a `failure(...)` makes it reject), can change an answer later with `answer`, fire an event
 * with `emit` and read the calls with `calls`. Preferences answer their defaults unless a test
 * says otherwise.
 */
export async function mockIpc(page: Page, given: Record<string, unknown>): Promise<void> {
  const answers = { ...PREFERENCE_DEFAULTS, ...given };
  await page.addInitScript((answers) => {
    let next = 1;
    const callbacks = new Map<number, (payload: unknown) => void>();
    // event name -> listener ids (the callback ids handed to plugin:event|listen)
    const listeners = new Map<string, Set<number>>();
    const state: MockState = {
      answers,
      calls: [],
      answeredAt: {},
      emit: (event, payload) => {
        for (const id of listeners.get(event) ?? []) callbacks.get(id)?.({ event, id, payload });
      },
    };
    Object.assign(window, {
      __pardMock: state,
      __TAURI_INTERNALS__: {
        invoke: async (cmd: string, args: Record<string, unknown> | undefined) => {
          if (cmd === "plugin:event|listen") {
            const event = String(args?.event);
            const handler = Number(args?.handler);
            const set = listeners.get(event) ?? new Set<number>();
            set.add(handler);
            listeners.set(event, set);
            return handler;
          }
          if (cmd === "plugin:event|unlisten") return null;
          state.calls.push({ cmd, args });
          if (!(cmd in state.answers)) throw new Error(`no mock for the command ${cmd}`);
          const answer = state.answers[cmd];
          if (answer !== null && typeof answer === "object" && "$error" in answer) {
            throw (answer as Failure).$error;
          }
          state.answeredAt[cmd] = performance.now();
          return answer;
        },
        transformCallback: (callback: (payload: unknown) => void) => {
          const id = next++;
          callbacks.set(id, callback);
          return id;
        },
        unregisterCallback: (id: number) => callbacks.delete(id),
      },
      __TAURI_EVENT_PLUGIN_INTERNALS__: {
        unregisterListener: (event: string, id: number) => listeners.get(event)?.delete(id),
      },
    });
  }, answers);
}

/** Changes what `cmd` answers from now on. */
export async function answer(page: Page, cmd: string, value: unknown): Promise<void> {
  await page.evaluate(([cmd, value]) => {
    window.__pardMock.answers[cmd as string] = value;
  }, [cmd, value] as const);
}

/** Fires an event as the app would, with the name bindings.ts uses (`auth-changed`, ...). */
export async function emit(page: Page, event: string, payload: unknown): Promise<void> {
  await page.evaluate(([event, payload]) => window.__pardMock.emit(event as string, payload), [
    event,
    payload,
  ] as const);
}

/** The calls the page made to `cmd`, in order. */
export async function calls(page: Page, cmd: string): Promise<Call[]> {
  return page.evaluate((cmd) => window.__pardMock.calls.filter((c) => c.cmd === cmd), cmd);
}

/** What `snapshot` and `fetch` answer when the cache holds nothing. */
export const EMPTY_SNAPSHOT = { issues: [], project_items: [] };

/** Issue `number` of kuxyy/pard as `snapshot` and `fetch` return it. */
export function issueView(number: number, title = `Issue ${number}`) {
  return {
    node_id: `I_${number}`,
    repo: "kuxyy/pard",
    number,
    title,
    body: "",
    state: "Open",
    labels: [],
    updated_at: "2026-12-09T00:00:00Z",
    sub_issues: [],
    blocked_by: [],
  };
}

/** A Project item of the issue `I_${number}` as `snapshot` and `fetch` return it. */
export function itemView(number: number, project: string, fields: Record<string, string>) {
  return {
    node_id: `PVTI_${project}_${number}`,
    project_id: project,
    content_id: `I_${number}`,
    fields,
    updated_at: "2026-12-09T00:00:00Z",
  };
}

const STATUSES = ["Backlog", "Todo", "In progress", "Done"];
const PRIORITIES = ["P0", "P1", "P2", "P3"];
const LABELS = ["bug", "docs", "ui", "engine"];

/**
 * A large workspace for the list: `count` open issues of kuxyy/pard, each in the Project
 * `PVT_roadmap` with a Status and a Priority, every 7th without a Project. Deterministic.
 */
export function manySnapshot(count: number) {
  const issues = [];
  const items = [];
  for (let n = 1; n <= count; n++) {
    const day = String((n % 28) + 1).padStart(2, "0");
    issues.push({
      ...issueView(n, `Generated issue ${n}`),
      labels: [pick(LABELS, n)],
      updated_at: `2026-11-${day}T00:00:00Z`,
      body: "x".repeat(1024),
    });
    if (n % 7 !== 0) {
      items.push(
        itemView(n, "PVT_roadmap", { Status: pick(STATUSES, n), Priority: pick(PRIORITIES, n) }),
      );
    }
  }
  return { issues, project_items: items };
}

function pick(values: readonly string[], n: number): string {
  return values[n % values.length] ?? "";
}
