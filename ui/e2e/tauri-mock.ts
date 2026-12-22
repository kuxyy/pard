import type { Page } from "@playwright/test";

/** An answer that makes the command fail: `commands.*` reject with this message. */
export interface Failure {
  $error: string;
}

export function failure(message: string): Failure {
  return { $error: message };
}

/** A refusal of a pard project command, as the engine sends it: a stable `code` and a message. */
export function refused(code: string, message: string): { $error: unknown } {
  return { $error: { code, message } };
}

/** What the preference and comment commands answer when a test does not say. */
const PREFERENCE_DEFAULTS: Record<string, unknown> = {
  appearance: { theme: "Pard Dark", ui_font: null, mono_font: null, themes: [] },
  system_fonts: [],
  set_appearance: null,
  priority_icons: "Lines",
  set_priority_icons: null,
  // A change was queued; `false` when the engine already showed that value.
  edit_issue: true,
  set_issue_state: true,
  // No newer pard: the sidebar shows no Update button.
  check_update: null,
  apply_update: null,
  delete_issue: true,
  set_issue_planning: true,
  create_issue: null,
  last_issue_repo: null,
  // A refused new issue: as it was made (`null`: not refused), and its discard.
  refused_create: null,
  discard_issue: null,
  // The comment box: who the viewer is, an empty draft, and writes that were queued.
  viewer: "kuxyy",
  comment_draft: "",
  set_comment_draft: null,
  post_comment: null,
  edit_comment: true,
  delete_comment: true,
  // Pard projects (ADR-0013): saved with the id the engine made, deleted and reordered; no labels known.
  save_pard_project: "pp_made",
  delete_pard_project: null,
  reorder_pard_projects: null,
  // Saved views and sidebar preferences.
  save_saved_view: "sv_made",
  set_saved_view_pinned: null,
  delete_saved_view: null,
  sidebar_preferences: {
    workspace_collapsed: false,
    more_expanded: false,
    hidden_modules: ["actions", "releases", "documents"],
    collapsed_projects: [],
  },
  set_sidebar_preferences: null,
  repo_issue_options: [],
  // A row's context menu: a page opened in the browser and text put on the clipboard.
  open_on_github: null,
  copy_text: null,
  // The Inbox: a read or a done queued, a snooze or a mute stored and taken back.
  mark_inbox_read: true,
  mark_inbox_done: true,
  snooze_inbox: true,
  unsnooze_inbox: true,
  mute_inbox: true,
  unmute_inbox: true,
  // Releases (milestone 10)
  request_release_comparison: null,
  get_release_comparison: null,
  request_release_notes: null,
  cancel_release_notes: null,
  get_release_notes: null,
  local_release_drafts: [],
  save_local_release_draft: null,
  create_release_draft: null,
  edit_release_draft: true,
  publish_release: null,
  discard_release_draft: null,
  // Pull requests: the engine told what is on screen and who the agents are; no detail read yet;
  // empty drafts; writes queued.
  set_visible_prs: null,
  // "Sync now": the engine's probes made due; nothing comes back.
  refresh_now: null,
  set_known_agents: null,
  pr_detail: null,
  request_pr_detail: null,
  request_pr_detail_all: null,
  pr_checks: [],
  pr_comment_draft: "",
  set_pr_comment_draft: null,
  pr_review_draft: "",
  set_pr_review_draft: null,
  post_pr_comment: null,
  submit_pr_review: null,
  set_pr_draft: true,
  retry_failed_check: true,
  merge_pr: true,
  delete_pr_branch: true,
  request_pr_reviewer: true,
};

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
  /** Answers held back by `deferred(name)`, settled later with `settle`. */
  deferred: Record<string, { resolve: (value: unknown) => void; reject: (error: unknown) => void }[]>;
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
  // Images in issue bodies and avatars can otherwise bypass the mocked engine entirely.
  await page.context().route(
    (url) => url.hostname !== "localhost",
    (route) => route.abort("internetdisconnected"),
  );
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
      deferred: {},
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
          let answer = state.answers[cmd];
          if (answer && typeof answer === "object" && "$byIssue" in answer) {
            const { $byIssue, fallback } = answer as { $byIssue: Record<string, unknown>; fallback: unknown };
            answer = $byIssue[String(args?.issueId)] ?? fallback;
          }
          if (answer && typeof answer === "object" && "$byArg" in answer) {
            const { $byArg, answers: byValue, fallback } = answer as {
              $byArg: string;
              answers: Record<string, unknown>;
              fallback: unknown;
            };
            let value: unknown = args;
            for (const part of $byArg.split(".")) value = (value as Record<string, unknown> | undefined)?.[part];
            answer = String(value) in byValue ? byValue[String(value)] : fallback;
          }
          // An answer held back until the test settles it, to see what a late answer does.
          if (answer !== null && typeof answer === "object" && "$deferred" in answer) {
            const name = String((answer as { $deferred: string }).$deferred);
            return new Promise((resolve, reject) => {
              (state.deferred[name] ??= []).push({ resolve, reject });
            });
          }
          // A command that never answers, to see a loading state.
          if (answer !== null && typeof answer === "object" && "$pending" in answer) return new Promise(() => {});
          if (answer !== null && typeof answer === "object" && "$error" in answer) {
            throw (answer as Failure).$error;
          }
          state.answeredAt[cmd] = performance.now();
          // A snapshot written before comments, releases or pull requests existed holds none.
          if ((cmd === "snapshot" || cmd === "fetch") && answer !== null && typeof answer === "object") {
            const obj = answer as Record<string, unknown>;
            return {
              comments: [],
              inbox: [],
              releases: [],
              tags: [],
              milestones: [],
              pull_requests: [],
              planning: [],
              ...obj,
            };
          }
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

/** An answer that never arrives: the command stays pending. */
export const PENDING = { $pending: true };

/**
 * Answers by one argument of the call, named by its path (`request.target_oid`): the answer under
 * its value, or `fallback`.
 */
export function byArg(path: string, answers: Record<string, unknown>, fallback: unknown = null) {
  return { $byArg: path, answers, fallback };
}

/** An answer held back until `settle(page, name, ...)`: every call waits for it. */
export function deferred(name: string) {
  return { $deferred: name };
}

/** Answers every call waiting on `deferred(name)`; a `failure(...)` makes them reject. */
export async function settle(page: Page, name: string, value: unknown): Promise<void> {
  await page.evaluate(([name, value]) => {
    const waiting = window.__pardMock.deferred[name as string] ?? [];
    window.__pardMock.deferred[name as string] = [];
    for (const w of waiting) {
      if (value !== null && typeof value === "object" && "$error" in value) w.reject((value as { $error: string }).$error);
      else w.resolve(value);
    }
  }, [name, value] as const);
}

/** How many calls wait on `deferred(name)`. */
export async function waiting(page: Page, name: string): Promise<number> {
  return page.evaluate((name) => window.__pardMock.deferred[name]?.length ?? 0, name);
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
/** A pard project as `snapshot` and `fetch` return it; a source is `repo` or `[repo, label]`. */
export function pardProjectView(
  id: string,
  name: string,
  sources: (string | [string, string])[],
  icon = "box",
  color: string | null = null,
) {
  return {
    id,
    name,
    icon,
    color,
    sources: sources.map((s) => (typeof s === "string" ? { repo: s, label: null } : { repo: s[0], label: s[1] })),
  };
}

export function savedViewView(
  id: string,
  name: string,
  opts: {
    project_id?: string | null;
    pinned?: boolean;
    icon?: string;
    color?: string | null;
    layout?: "List" | "Board" | "Timeline" | "Split";
    filters?: Partial<{
      text: string;
      status: string | null;
      label: string | null;
      priority: string | null;
      milestone: string | null;
      repo: string | null;
    }>;
  } = {},
) {
  return {
    id,
    name,
    icon: opts.icon ?? "layers",
    color: opts.color ?? null,
    project_id: opts.project_id ?? null,
    pinned: opts.pinned ?? false,
    layout: opts.layout ?? "List",
    filters: {
      text: "",
      status: null,
      label: null,
      priority: null,
      milestone: null,
      repo: null,
      ...opts.filters,
    },
  };
}

export const EMPTY_SNAPSHOT = {
  issues: [],
  comments: [],
  inbox: [],
  releases: [],
  tags: [],
  milestones: [],
  pull_requests: [],
  planning: [],
  saved_views: [],
};

/** Comment `id` on issue `number` of kuxyy/pard as `snapshot` and `fetch` return it. */
export function commentView(id: number, number: number, body = `Comment ${id}`, minute = 0) {
  // From noon UTC, so the date reads the same in every time zone people work in.
  const at = `2026-12-09T${String(12 + (Math.floor(minute / 60) % 12)).padStart(2, "0")}:${String(minute % 60).padStart(2, "0")}:00Z`;
  return {
    node_id: `IC_${id}`,
    repo: "kuxyy/pard",
    issue_number: number,
    author_login: "octocat",
    author_avatar_url: AVATAR,
    body,
    created_at: at,
    updated_at: at,
    write: null,
  };
}

/** A comment body as agents write them: a paragraph, a list and some code. */
export const AGENT_COMMENT = [
  "Ran the **simulated day** again with comments on. Peak hour stays under the target.",
  "",
  "- REST: 315 of 1,500",
  "- GraphQL: 360 of 1,500",
  "",
  "```text",
  "cargo test -p engine simulated_day -- --nocapture",
  "```",
].join("\n");

/** Inbox row `key` as `snapshot` and `fetch` return it: an unread GitHub thread, by default. */
export function inboxView(key: string, title: string, at: string, extra: Record<string, unknown> = {}) {
  return {
    key,
    state_key: `thread:${key}`,
    thread_id: key,
    source: "GitHubThread",
    repo: "kuxyy/pard",
    repo_id: null,
    reason: "mention",
    title,
    detail: null,
    event_time: at,
    revision: at,
    unread: true,
    target: null,
    visibility: { kind: "Visible" },
    write: null,
    ...extra,
  };
}

/** A 1 × 1 PNG avatar, so no test reaches the network for a picture. */
export const AVATAR =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwAFAQH/q9LS9QAAAABJRU5ErkJggg==";

/** Issue `number` of kuxyy/pard as `snapshot` and `fetch` return it. */
export function issueView(number: number, title = `Issue ${number}`) {
  return {
    node_id: `I_${number}`,
    repo: "kuxyy/pard",
    number,
    title,
    body: "",
    state: "Open",
    labels: [] as { name: string; color: string }[],
    assignees: [] as { login: string; avatar_url: string }[],
    updated_at: "2026-12-09T00:00:00Z",
    sub_issues: [] as string[],
    blocked_by: [] as string[],
    planning: { status: null, priority: null, effort: null, milestone: null } as {
      status: { name: string; category: string } | null;
      priority: string | null;
      effort: string | null;
      milestone: { number: number; title: string } | null;
    },
    write: null as WriteView | null,
  };
}

/** Where the latest change made in pard to an item stands, as the engine reports it. */
export type WriteView = { state: "Pending" } | { state: "Retrying"; error: string } | { state: "Rejected"; reason: string };

type Category = "Backlog" | "Planned" | "Started" | "Completed" | "NotPlanned" | "Duplicate" | "Other";

/** What GitHub offers as statuses, in its order, with each one's category. */
export const GITHUB_STATUSES: [string, Category][] = [
  ["Backlog", "Backlog"],
  ["Todo", "Planned"],
  ["In progress", "Started"],
  ["Done", "Completed"],
  ["Not planned", "NotPlanned"],
];

/**
 * What `repo` offers to plan with, as `snapshot` and `fetch` return it: statuses (name and
 * category), a Priority field and an Effort field (`null`: the owner has not turned it on).
 */
export function planningView(
  repo: string,
  options: {
    statuses?: [string, Category][];
    priority?: string[] | null;
    effort?: string[] | null;
    /** By default every owner but `kuxyy` is an organization. */
    organization?: boolean;
  } = {},
) {
  const statuses = options.statuses ?? GITHUB_STATUSES;
  const field = (name: string, names: string[] | null | undefined) =>
    names == null
      ? null
      : {
          id: `${repo}_${name}`,
          options: names.map((n, at) => ({ id: `${repo}_${name}_${at}`, name: n, color: "GRAY" })),
        };
  return {
    repo,
    in_organization: options.organization ?? !repo.startsWith("kuxyy/"),
    statuses: statuses.map(([name, category], at) => ({ id: `${repo}_status_${at}`, name, category })),
    priority: field("priority", options.priority === undefined ? ["P0", "P1", "P2", "P3"] : options.priority),
    effort: field("effort", options.effort === undefined ? ["S", "M", "L"] : options.effort),
  };
}

/** A repository milestone as `snapshot` and `fetch` return it. */
export function milestoneView(
  repo: string,
  number: number,
  title: string,
  dueOn: string | null = null,
  state: "open" | "closed" = "open",
) {
  return {
    node_id: `M_${repo}_${number}`,
    repo,
    number,
    title,
    description: "",
    state,
    due_on: dueOn === null ? null : `${dueOn}T00:00:00Z`,
    open_issues: 0,
    closed_issues: 0,
    updated_at: "2026-12-09T00:00:00Z",
  };
}

/** Issue `number` of kuxyy/pard with its own planning: `status` as `[name, category]`. */
export function plannedView(
  number: number,
  title: string,
  planning: {
    status?: [string, Category] | null;
    priority?: string | null;
    effort?: string | null;
    milestone?: [number, string] | null;
  } = {},
  extra: Record<string, unknown> = {},
) {
  const { status = null, priority = null, effort = null, milestone = null } = planning;
  return {
    ...issueView(number, title),
    state: status !== null && ["Completed", "NotPlanned", "Duplicate"].includes(status[1]) ? "Closed" : "Open",
    planning: {
      status: status === null ? null : { name: status[0], category: status[1] },
      priority,
      effort,
      milestone: milestone === null ? null : { number: milestone[0], title: milestone[1] },
    },
    ...extra,
  };
}

/** Issue `number` of kuxyy/pard in Todo. */
export function todoView(number: number, title = `Issue ${number}`) {
  return plannedView(number, title, { status: ["Todo", "Planned"] });
}

/** The planning of kuxyy/pard in the generated workspace, with the usual names. */
export const PARD_PLANNING = planningView("kuxyy/pard");

const STATUSES = ["Backlog", "Todo", "In progress", "Done"]; // the first four of GITHUB_STATUSES
const PRIORITIES = ["P0", "P1", "P2", "P3"];
const LABELS = ["bug", "docs", "ui", "engine"];

/**
 * A large workspace for the list: `count` open issues of kuxyy/pard, each with a status and a
 * priority, every 7th with none. Deterministic.
 */
export function manySnapshot(count: number, commentsPerIssue = 0) {
  const issues = [];
  const comments = [];
  for (let n = 1; n <= count; n++) {
    const day = String((n % 28) + 1).padStart(2, "0");
    const [name, category] = GITHUB_STATUSES[n % STATUSES.length] ?? GITHUB_STATUSES[0] ?? ["Backlog", "Backlog"];
    const planned = n % 7 !== 0;
    issues.push({
      ...plannedView(
        n,
        `Generated issue ${n}`,
        planned ? { status: [name, category], priority: pick(PRIORITIES, n) } : {},
        {
          labels: [{ name: pick(LABELS, n), color: "d73a4a" }],
          updated_at: `2026-11-${day}T00:00:00Z`,
          body: "x".repeat(1024),
        },
      ),
    });
    for (let k = 0; k < commentsPerIssue; k++) {
      const id = n * commentsPerIssue + k;
      comments.push(commentView(id, n, AGENT_COMMENT, id % 1440));
    }
  }
  return { issues, comments, planning: [PARD_PLANNING] };
}

function pick(values: readonly string[], n: number): string {
  return values[n % values.length] ?? "";
}

/**
 * A color token as the browser computes it (`rgb(...)`), to compare with an element's color.
 * Text people read uses `text/secondary` at the faintest: `text/muted` is about 3:1 on the
 * window background, below AA, and is kept for placeholders, disabled text and decoration.
 */
export async function tokenRgb(page: Page, token: string): Promise<string> {
  return page.evaluate((name) => {
    const probe = document.createElement("span");
    probe.style.color = `var(${name})`;
    document.body.append(probe);
    const rgb = getComputedStyle(probe).color;
    probe.remove();
    return rgb;
  }, token);
}

/**
 * Captures a review screenshot only when `E2E_SCREENSHOTS=1` is set, keeping default E2E runs fast
 * while preserving every visual review artifact on demand.
 */
export async function snap(page: Page, path: string): Promise<void> {
  if (process.env.E2E_SCREENSHOTS === "1") await page.screenshot({ path });
}

/** Leaves the Project the app starts in for the list across every Project. */
export async function openAllIssues(page: Page): Promise<void> {
  await page.locator(".sidebar").getByRole("button", { name: "All issues" }).click();
}
