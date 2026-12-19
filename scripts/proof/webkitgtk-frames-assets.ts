// Prints, as JSON, what scripts/proof/webkitgtk-frames.py puts into a real WebKitGTK page: the e2e
// Tauri IPC mock as a script for document start, answering with one crowded issue row (labels, a
// linked PR and Projects) that stacks its pills. Run by the Python proof (node strips the types);
// not part of the suite.
import {
  AVATAR,
  EMPTY_SNAPSHOT,
  mockIpc,
  pardProjectView,
  PARD_PLANNING,
  plannedView,
} from "../../ui/e2e/tauri-mock.ts";

let init = "";
// `mockIpc` only needs a page to route requests and to hand its init script to.
const page = {
  context: () => ({ route: async () => {} }),
  addInitScript: async (script: (arg: unknown) => void, arg: unknown) => {
    init += `(${script.toString()})(${JSON.stringify(arg)});\n`;
  },
};

const pr = {
  node_id: "PR_68",
  repo: "kuxyy/pard",
  repo_id: "R_pard",
  number: 68,
  title: "PR 68",
  author: { login: "octo-agent[bot]", avatar_url: AVATAR, is_bot: true },
  labels: [],
  state: "merged",
  is_draft: false,
  head_oid: "sha680000000",
  head_ref_name: "agent/pr-68",
  head_ref_id: "REF_68",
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
  group: null,
  closing_issue_ids: Array.from({ length: 12 }, (_, i) => `I_${i + 1}`),
  url: "https://github.com/kuxyy/pard/pull/68",
  created_at: "2026-12-08T10:00:00Z",
  updated_at: "2026-12-08T11:00:00Z",
  merged_at: "2026-12-09T00:00:00Z",
  closed_at: null,
  body: "",
  write: null,
};

const labels = [
  { name: "Hub", color: "8b949e" },
  { name: "Improvement", color: "3b82f6" },
  { name: "waiting for the upstream release", color: "0075ca" },
  { name: "Docs", color: "d73a4a" },
];
const issues = Array.from({ length: 12 }, (_, i) =>
  plannedView(i + 1, `Agent hangs on the pending review, case ${i + 1}`, { status: ["Todo", "Planned"] }, {
    labels,
    assignees: [{ login: "octocat", avatar_url: AVATAR }],
  }),
);

await mockIpc(page as never, {
  app_info: { name: "pard", header: "less noise. more progress.", version: "0.1.0" },
  appearance: { theme: "Pard Dark", ui_font: null, mono_font: null, themes: [] },
  auth_state: true,
  sources: { repos: ["kuxyy/pard"] },
  available_sources: { repos: [] },
  snapshot: {
    ...EMPTY_SNAPSHOT,
    issues,
    planning: [PARD_PLANNING],
    pard_projects: [pardProjectView("pp_haven", "Haven", ["kuxyy/pard"]), pardProjectView("pp_all", "Everything", ["kuxyy/pard"])],
    pull_requests: [pr],
  },
  fetch: EMPTY_SNAPSHOT,
});
console.log(JSON.stringify({ init }));
