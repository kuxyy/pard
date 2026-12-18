import {
  AGENT_COMMENT,
  AVATAR,
  commentView,
  EMPTY_SNAPSHOT,
  inboxView,
  milestoneView,
  PARD_PLANNING,
  plannedView,
} from "./tauri-mock.ts";

// The signed-in app the font checks look at: fonts.spec.ts and scripts/proof/webkitgtk-fonts.py.

export const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };
const AGENT = { login: "octo-agent[bot]", avatar_url: AVATAR, is_bot: true };

function prView(number: number, extra: Record<string, unknown> = {}) {
  return {
    node_id: `PR_${number}`,
    repo: "kuxyy/pard",
    repo_id: "R_pard",
    number,
    title: `PR ${number}`,
    author: AGENT,
    labels: [{ name: "bug", color: "d73a4a" }],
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
    review_decision: "review_required",
    requested_reviewers: [],
    check_rollup: "success",
    merge_eligibility: "mergeable",
    group: "NeedsReview",
    closing_issue_ids: [] as string[],
    url: `https://github.com/kuxyy/pard/pull/${number}`,
    created_at: "2026-12-12T10:00:00Z",
    updated_at: "2026-12-12T11:00:00Z",
    merged_at: null,
    closed_at: null,
    body: "",
    write: null,
    ...extra,
  };
}

const PR = prView(41);
export const PR_DETAIL = {
  summary: PR,
  body: "## What\n\n- **Adds** the `thing`\n\n```text\ncargo test -p engine\n```",
  reviews: [],
  comments: [],
  timeline: [],
  files: [{ path: "src/lib.rs", additions: 12, deletions: 3, status: "modified" }],
  checks: [],
  load_states: {},
};

export const REPO = "kuxyy/pard";
const WORKFLOW = {
  id: "10",
  node_id: "W_10",
  repo: REPO,
  name: "CI",
  path: ".github/workflows/ci.yml",
  state: "active",
  dispatchable: false,
  html_url: "",
  updated_at: "2026-12-12T00:00:00Z",
};
const RUN = {
  id: "101",
  node_id: "WFR_101",
  repo: REPO,
  workflow_id: "10",
  workflow_name: "CI",
  name: "CI",
  run_number: 101,
  attempt: 1,
  status: "completed",
  conclusion: "success",
  head_sha: "abcdef1234567",
  head_branch: "main",
  event: "push",
  actor_login: "kuxyy",
  actor_avatar_url: "",
  html_url: "",
  created_at: "2026-12-12T10:01:00Z",
  started_at: "2026-12-12T10:01:00Z",
  updated_at: "2026-12-12T10:01:30Z",
  completed_at: "2026-12-12T10:01:30Z",
  last_transition_at: null,
  last_active_observed_at: null,
};

const RELEASE = {
  node_id: "RE_1",
  database_id: "1",
  repo: REPO,
  tag_name: "v1.0.0",
  target_commitish: "main",
  name: "Release v1.0.0",
  body: "First stable release",
  draft: false,
  prerelease: false,
  author_login: "kuxyy",
  author_avatar_url: "",
  created_at: "2026-12-01T00:00:00Z",
  published_at: "2026-12-01T00:00:00Z",
  updated_at: "2026-12-01T00:00:00Z",
  html_url: "https://github.com/kuxyy/pard/releases/tag/v1.0.0",
  write: null,
};

export const SNAPSHOT = {
  ...EMPTY_SNAPSHOT,
  issues: [
    plannedView(1, "Fix the sync loop", { status: ["Todo", "Planned"], priority: "P1" }, { updated_at: "2026-12-08T12:00:00Z", body: "The `RateLimited` read **stalls**." }),
    plannedView(2, "Write the list docs", { status: ["Todo", "Planned"] }, { updated_at: "2026-12-07T00:00:00Z" }),
  ],
  comments: [commentView(1, 1, AGENT_COMMENT), commentView(2, 1, "Looks good <kbd>Ctrl</kbd>")],
  pull_requests: [PR, prView(42, { title: "Draft the inbox", is_draft: true, group: "Draft" })],
  inbox: [inboxView("n1", "Review requested on kuxyy/pard#41", "2026-12-12T09:00:00Z")],
  releases: [RELEASE],
  tags: [{ key: "kuxyy/pard:v1.0.0", repo: REPO, name: "v1.0.0", commit_oid: "aaa1111" }],
  milestones: [milestoneView(REPO, 1, "v1.1.0", "2999-01-01")],
  planning: [PARD_PLANNING],
  actions_workflows: [WORKFLOW],
  actions_runs: [RUN],
};

export const AVAILABLE = {
  repos: [
    { full_name: "kuxyy/pard", private: false, archived: false },
    { full_name: "kuxyy/notes", private: true, archived: false },
  ],
  projects: [],
};

/** What the mocked engine answers for the signed-in app (the argument of `mockIpc`). */
export const SIGNED_IN = {
  app_info: APP_INFO,
  auth_state: true,
  sources: { repos: [REPO] },
  available_sources: AVAILABLE,
  set_sources: null,
  sign_out: null,
  snapshot: SNAPSHOT,
  fetch: SNAPSHOT,
  pr_detail: PR_DETAIL,
  actions_request_run_detail: 1,
  actions_run_detail: null,
  system_fonts: [],
};
