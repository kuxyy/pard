import { type Page } from "@playwright/test";
import { issueView, itemView, mockIpc, ROADMAP } from "./tauri-mock.ts";

// Shared by the specs of the pull request state chip: a signed-in app whose issues have pull
// requests of every state.

export const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

/** Pull request `number` of kuxyy/pard as `snapshot` and `fetch` return it. */
export function prView(number: number, extra: Record<string, unknown> = {}) {
  return {
    node_id: `PR_${number}`,
    repo: "kuxyy/pard",
    repo_id: "R_pard",
    number,
    title: `PR ${number}`,
    author: { login: "octo-agent[bot]", avatar_url: "", is_bot: true },
    labels: [] as { name: string; color: string }[],
    state: "open",
    is_draft: false,
    head_oid: `sha${number}0000000`,
    head_ref_name: `agent/pr-${number}`,
    head_ref_id: `REF_${number}`,
    head_repo: "kuxyy/pard",
    head_repo_id: "R_pard",
    base_ref_name: "main",
    is_head_default_branch: false,
    head_branch_deleted: false,
    default_merge_method: "Squash",
    review_decision: "none",
    requested_reviewers: [],
    check_rollup: "success",
    merge_eligibility: "mergeable",
    group: "ReadyToMerge",
    closing_issue_ids: [] as string[],
    url: `https://github.com/kuxyy/pard/pull/${number}`,
    created_at: "2026-12-12T10:00:00Z",
    updated_at: `2026-12-12T11:${String(number).padStart(2, "0")}:00Z`,
    merged_at: null,
    closed_at: null,
    write: null,
    ...extra,
  };
}

/** The states the chip shows, each with the pull request fields that would give it. */
export const STATES = [
  { group: "Draft", label: "Draft", icon: "draft", tone: "muted", extra: { is_draft: true } },
  { group: "ChecksFailed", label: "Checks failed", icon: "check", tone: "failure", extra: { check_rollup: "failure" } },
  { group: "ChangesRequested", label: "Changes requested", icon: "comment-plus", tone: "failure", extra: { review_decision: "changes_requested" } },
  { group: "Conflicts", label: "Conflicts", icon: "alert", tone: "failure", extra: { merge_eligibility: "conflicting" } },
  { group: "ChecksRunning", label: "Checks running", icon: "check", tone: "running", extra: { check_rollup: "pending" } },
  { group: "NeedsReview", label: "Needs review", icon: "eye", tone: "queued", extra: { review_decision: "review_required" } },
  { group: "Blocked", label: "Blocked", icon: "ban", tone: "queued", extra: { merge_eligibility: "blocked" } },
  { group: "ReadyToMerge", label: "Ready to merge", icon: "check", tone: "success", extra: {} },
  { group: "Checking", label: "Checking", icon: "check", tone: "queued", extra: { merge_eligibility: "unknown" } },
] as const;

const STATUSES = ["Backlog", "Todo", "In progress", "Done"];

/** An issue per state (numbers 1..9), each closed by the pull request of the same number. */
export function stateSnapshot() {
  return {
    projects: [ROADMAP],
    project_items: STATES.map((_, i) => itemView(i + 1, "PVT_roadmap", { Status: STATUSES[i % STATUSES.length] ?? "Todo" })),
    issues: STATES.map((s, i) => ({
      ...issueView(i + 1, `Issue with a pull request that is ${s.label.toLowerCase()}`),
      labels: [
        { name: "bug", color: "d73a4a" },
        { name: "ui", color: "0075ca" },
      ],
      updated_at: `2026-12-09T0${i}:00:00Z`,
    })),
    pull_requests: STATES.map((s, i) =>
      prView(i + 1, { group: s.group, closing_issue_ids: [`I_${i + 1}`], title: `Fix ${s.label}`, ...s.extra }),
    ),
  };
}

export function signedIn(page: Page, snapshot: Record<string, unknown>, extra: Record<string, unknown> = {}) {
  return mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"], projects: [] },
    available_sources: { repos: [], projects: [] },
    set_sources: null,
    sign_out: null,
    snapshot: { issues: [], project_items: [], projects: [], comments: [], ...snapshot },
    fetch: { issues: [], project_items: [], projects: [], comments: [], pull_requests: [] },
    ...extra,
  });
}
