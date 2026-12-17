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

/** What the preference, mapping, field and comment commands answer when a test does not say. */
const PREFERENCE_DEFAULTS: Record<string, unknown> = {
  appearance: { theme: "Pard Dark", ui_font: null, mono_font: null, themes: [] },
  system_fonts: [],
  set_appearance: null,
  priority_icons: "Lines",
  set_priority_icons: null,
  set_project_mapping: null,
  // A change was queued; `false` when the engine already showed that value.
  set_issue_field: true,
  edit_issue: true,
  set_issue_state: true,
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
  repo_issue_options: [],
  // A new Project and a field added to one: queued; the workflows page opened, and the
  // Projects' workflows asked to be read again.
  create_project: null,
  add_project_field: null,
  open_workflows: null,
  // A row's context menu: a page opened in the browser and text put on the clipboard.
  open_on_github: null,
  copy_text: null,
  refresh_project_workflows: null,
  // A readme and a repository link queued, and pard's initial status per Project.
  set_project_readme: null,
  link_repository: null,
  set_initial_status: null,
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
  local_release_draft: null,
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
  icon = "Cube",
) {
  return {
    id,
    name,
    icon,
    sources: sources.map((s) => (typeof s === "string" ? { repo: s, label: null } : { repo: s[0], label: s[1] })),
  };
}

export const EMPTY_SNAPSHOT = {
  issues: [],
  project_items: [],
  projects: [],
  comments: [],
  inbox: [],
  releases: [],
  tags: [],
  milestones: [],
  pull_requests: [],
  planning: [],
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

/** A Project item of the issue `I_${number}` as `snapshot` and `fetch` return it. */
export function itemView(
  number: number,
  project: string,
  fields: Record<string, string>,
  write: WriteView | null = null,
) {
  return {
    node_id: `PVTI_${project}_${number}`,
    project_id: project,
    content_id: `I_${number}`,
    fields,
    updated_at: "2026-12-09T00:00:00Z",
    write,
  };
}

type Meaning = "Backlog" | "Todo" | "InProgress" | "Done" | "Canceled";
type Level = "Urgent" | "High" | "Medium" | "Low";

/**
 * A chosen Project as `snapshot` and `fetch` return it, with its fields read: Status options
 * (name and meaning), a priority field named `priorityName` (`null`: none found) with its options
 * (name and level), and a cycle field named `cycleName` with its iterations.
 */
export function projectView(
  id: string,
  title: string,
  options: {
    status?: [string, Meaning][];
    priorityName?: string | null;
    priority?: [string, Level][];
    cycleName?: string | null;
    cycles?: string[];
    extraFields?: { id: string; name: string; data_type: string }[];
    fieldsLoaded?: boolean;
    initialStatus?: string | null;
    statusSetByGithub?: boolean;
    githubStatus?: string | null;
    url?: string | null;
    repositories?: string[];
    readme?: string | null;
    shortDescription?: string | null;
    views?: ReturnType<typeof githubView>[];
  } = {},
) {
  const status = options.status ?? [];
  const priority = options.priority ?? [];
  const priorityName = options.priorityName === undefined ? "Priority" : options.priorityName;
  const cycleName = options.cycleName ?? null;
  const iterations = (options.cycles ?? []).map((t, at) => ({
    id: `${id}_cycle_${at}`,
    title: t,
    start_date: `2026-12-${String(1 + 7 * at).padStart(2, "0")}`,
    duration: 7,
  }));
  const select = (fieldId: string, name: string, names: string[]) => ({
    id: fieldId,
    name,
    data_type: "SingleSelect",
    options: names.map((n, at) => ({ id: `${fieldId}_${at}`, name: n })),
    iterations: [],
  });
  const fields = [
    select(`${id}_status`, "Status", status.map(([n]) => n)),
    ...(priorityName === null ? [] : [select(`${id}_priority`, priorityName, priority.map(([n]) => n))]),
    ...(cycleName === null
      ? []
      : [{ id: `${id}_cycle`, name: cycleName, data_type: "Iteration", options: [], iterations }]),
    ...(options.extraFields ?? []).map((f) => ({ ...f, options: [], iterations: [] })),
  ];
  return {
    id,
    title,
    fields,
    mapping: {
      status_field_id: `${id}_status`,
      priority_field_id: priorityName === null ? null : `${id}_priority`,
      cycle_field_id: cycleName === null ? null : `${id}_cycle`,
      estimate_field_id: null,
    },
    status_field_name: "Status",
    priority_field_name: priorityName,
    cycle_field_name: cycleName,
    estimate_field_name: null,
    status_options: status.map(([name, meaning], at) => ({ id: `${id}_status_${at}`, name, meaning })),
    priority_options: priority.map(([name, level], at) => ({ id: `${id}_priority_${at}`, name, level })),
    iterations,
    fields_loaded: options.fieldsLoaded ?? true,
    repositories: options.repositories ?? ["kuxyy/pard"],
    url: options.url === undefined ? "https://github.com/users/kuxyy/projects/1" : options.url,
    readme: options.readme ?? null,
    short_description: options.shortDescription ?? null,
    views: options.views ?? [],
    initial_status: options.initialStatus ?? null,
    status_set_by_github: options.statusSetByGithub ?? false,
    github_status: options.githubStatus ?? null,
    write: null,
  };
}

/** A Project's GitHub view as `snapshot` and `fetch` return it. */
export function githubView(
  number: number,
  name: string,
  layout: "Board" | "Table" | "Roadmap",
  filter = "",
  sortBy: { field: string; descending: boolean }[] = [],
) {
  return {
    id: `PVTV_${number}`,
    number,
    name,
    layout,
    filter,
    group_by: [] as string[],
    vertical_group_by: layout === "Board" ? ["Status"] : [],
    sort_by: sortBy,
  };
}

/** The Project `PVT_roadmap` of the generated workspace, with the usual names. */
export const ROADMAP = projectView("PVT_roadmap", "Roadmap", {
  status: [
    ["Backlog", "Backlog"],
    ["Todo", "Todo"],
    ["In progress", "InProgress"],
    ["Done", "Done"],
  ],
  priority: [
    ["P0", "Urgent"],
    ["P1", "High"],
    ["P2", "Medium"],
    ["P3", "Low"],
  ],
});

const STATUSES = ["Backlog", "Todo", "In progress", "Done"];
const PRIORITIES = ["P0", "P1", "P2", "P3"];
const LABELS = ["bug", "docs", "ui", "engine"];

/**
 * A large workspace for the list: `count` open issues of kuxyy/pard, each in the Project
 * `PVT_roadmap` with a Status and a Priority, every 7th without a Project. Deterministic.
 */
export function manySnapshot(count: number, commentsPerIssue = 0) {
  const issues = [];
  const items = [];
  const comments = [];
  for (let n = 1; n <= count; n++) {
    const day = String((n % 28) + 1).padStart(2, "0");
    issues.push({
      ...issueView(n, `Generated issue ${n}`),
      labels: [{ name: pick(LABELS, n), color: "d73a4a" }],
      updated_at: `2026-11-${day}T00:00:00Z`,
      body: "x".repeat(1024),
    });
    for (let k = 0; k < commentsPerIssue; k++) {
      const id = n * commentsPerIssue + k;
      comments.push(commentView(id, n, AGENT_COMMENT, id % 1440));
    }
    if (n % 7 !== 0) {
      items.push(
        itemView(n, "PVT_roadmap", { Status: pick(STATUSES, n), Priority: pick(PRIORITIES, n) }),
      );
    }
  }
  return { issues, project_items: items, projects: [ROADMAP], comments };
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
