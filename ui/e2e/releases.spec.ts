import { expect, test } from "@playwright/test";
import { answer, calls, emit, mockIpc } from "./tauri-mock.ts";

const SOURCES = { repos: ["kuxyy/pard"], projects: [] };

const SNAPSHOT = {
  issues: [],
  project_items: [],
  projects: [],
  comments: [],
  releases: [
    {
      node_id: "RE_1",
      database_id: "1",
      repo: "kuxyy/pard",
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
    },
  ],
  tags: [
    { key: "kuxyy/pard:v1.0.0", repo: "kuxyy/pard", name: "v1.0.0", commit_oid: "aaa1111" },
    { key: "kuxyy/pard:v1.1.0", repo: "kuxyy/pard", name: "v1.1.0", commit_oid: "bbb2222" },
  ],
  milestones: [
    {
      node_id: "MI_1",
      repo: "kuxyy/pard",
      number: 1,
      title: "v1.1.0 Milestone",
      description: "Next release",
      state: "open",
      due_on: null,
      open_issues: 1,
      closed_issues: 2,
      updated_at: "2026-12-10T00:00:00Z",
    },
  ],
};

test("both starting paths by keyboard, preview/dismiss notes without losing edits, and distinct states", async ({
  page,
}) => {
  await mockIpc(page, {
    auth_state: true,
    sources: SOURCES,
    snapshot: SNAPSHOT,
    request_release_comparison: {
      cache_key: "kuxyy/pard|aaa1111|bbb2222|",
      repo: "kuxyy/pard",
      base_tag: "v1.0.0",
      base_release_id: "RE_1",
      base_oid: "aaa1111",
      target_ref: "v1.1.0",
      target_oid: "bbb2222",
      milestone_id: null,
      commits: [
        {
          oid: "bbb2222",
          headline: "feat: releases screen",
          author_login: "kuxyy",
          committed_at: "2026-12-10T10:00:00Z",
        },
      ],
      merged_prs: [
        {
          node_id: "PR_12",
          number: 12,
          title: "Add releases screen",
          author_login: "kuxyy",
          merged_at: "2026-12-10T10:00:00Z",
          html_url: "https://github.com/kuxyy/pard/pull/12",
        },
      ],
      closed_issues: [
        {
          node_id: "I_7",
          number: 7,
          title: "Publish from pard",
          state: "closed",
          html_url: "https://github.com/kuxyy/pard/issues/7",
        },
      ],
      milestone_candidates: [
        {
          node_id: "PR_99",
          number: 99,
          title: "Unmerged WIP PR",
          kind: "pull_request",
          state: "open",
          merged: false,
          html_url: "https://github.com/kuxyy/pard/pull/99",
        },
      ],
      coverage: { kind: "Complete" },
      status: { state: "Complete" },
      next_cursor: null,
      updated_at: "2026-12-10T10:00:00Z",
    },
    request_release_notes: {
      request_id: "notes-1",
      status: { state: "Complete" },
      notes: {
        request_id: "notes-1",
        repo: "kuxyy/pard",
        tag_name: "v1.1.0",
        target_commitish: "bbb2222",
        previous_tag_name: "v1.0.0",
        name: "Generated v1.1.0",
        body: "## What's Changed\n* Add releases screen (#12)",
      },
    },
  });

  await page.goto("/");
  await expect(page.getByRole("region", { name: "Issue list" })).toBeVisible();

  // Navigate to Releases via keyboard sequence G R.
  await page.keyboard.press("g");
  await page.keyboard.press("r");
  await expect(page.getByRole("region", { name: "Releases" })).toBeVisible();
  await expect(page.getByRole("option", { name: /Release v1\.0\.0/ })).toBeVisible();
  await expect(page.getByRole("option", { name: /v1\.1\.0 Tag only/ })).toBeVisible();

  // Starting path 1 by keyboard: M -> draft from milestone (requires explicit tag & target).
  await page.keyboard.press("m");
  await expect(page.getByRole("heading", { name: "New release draft" })).toBeVisible();
  await expect(page.getByLabel("Tag name")).toHaveValue("");
  await expect(page.getByLabel("Target commit or branch")).toHaveValue("");
  // A milestone never supplies a commit: the tag and target are typed explicitly, and its
  // candidates stay apart from what the comparison proves was included.
  await page.getByLabel("Tag name").fill("v1.1.0");
  await page.getByLabel("Target commit or branch").fill("bbb2222");
  await expect(page.getByLabel("Milestone candidates")).toContainText("Unmerged WIP PR");
  await expect(page.getByRole("heading", { name: "Merged PRs (1)" })).toBeVisible();

  // Esc closes composer, then starting path 2 by keyboard: T -> draft from tag (supplies commit OID).
  await page.keyboard.press("Escape");
  await page.keyboard.press("j");
  await page.keyboard.press("t");
  await expect(page.getByLabel("Tag name")).toHaveValue("v1.1.0");
  await expect(page.getByLabel("Target commit or branch")).toHaveValue("bbb2222");

  // Type manual edits, generate notes preview, then dismiss without losing manual edits!
  await page.getByLabel("Release notes (Markdown)").fill("My handcrafted release notes");
  await page.getByRole("button", { name: /Generate notes/ }).click();
  await expect(page.getByLabel("Generated notes preview")).toBeVisible();
  await expect(page.getByLabel("Generated notes preview")).toContainText("Add releases screen (#12)");
  await page.getByRole("button", { name: "Dismiss" }).click();
  await expect(page.getByLabel("Generated notes preview")).toBeHidden();
  await expect(page.getByLabel("Release notes (Markdown)")).toHaveValue("My handcrafted release notes");

  // Create draft -> verify Pending, Rejected, and Published states are distinct.
  await page.getByRole("button", { name: "Create draft" }).click();
  const createCalls = await calls(page, "create_release_draft");
  expect(createCalls.length).toBe(1);

  const pendingDraft = {
    ...SNAPSHOT.releases[0],
    node_id: "draft-release-1",
    database_id: "0",
    tag_name: "v1.1.0",
    target_commitish: "bbb2222",
    name: "v1.1.0",
    body: "My handcrafted release notes",
    draft: true,
    published_at: null,
    write: { state: "Pending" },
  };
  await answer(page, "fetch", { ...SNAPSHOT, releases: [pendingDraft] });
  await emit(page, "changed", { entity: "Releases", ids: ["draft-release-1"] });
  await expect(page.locator(".release-badge.pending").first()).toHaveText("Pending");

  // Rejected state (retains editable input and shows distinct Rejected badge + reason).
  const rejectedDraft = {
    ...pendingDraft,
    write: { state: "Rejected", reason: "Tag already exists" },
  };
  await answer(page, "fetch", { ...SNAPSHOT, releases: [rejectedDraft] });
  await emit(page, "changed", { entity: "Releases", ids: ["draft-release-1"] });
  await expect(page.locator(".release-badge.rejected").first()).toHaveText("Rejected");
  await expect(page.getByText("Tag already exists")).toBeVisible();
  await expect(page.getByLabel("Release notes (Markdown)")).toHaveValue("My handcrafted release notes");

  // Confirmed Published state.
  const publishedRel = {
    ...pendingDraft,
    node_id: "RE_2",
    database_id: "2",
    draft: false,
    published_at: "2026-12-10T12:00:00Z",
    write: null,
  };
  await emit(page, "release-created-event", {
    temporary_id: "draft-release-1",
    node_id: "RE_2",
    database_id: "2",
  });
  await answer(page, "fetch", { ...SNAPSHOT, releases: [publishedRel] });
  await emit(page, "changed", { entity: "Releases", ids: ["draft-release-1", "RE_2"] });
  await expect(page.locator(".release-badge.published").first()).toHaveText("Published");
});
