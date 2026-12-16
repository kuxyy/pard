import { expect, test, type Locator } from "@playwright/test";
import { answer, byArg, calls, deferred, emit, failure, mockIpc, settle, tokenRgb, waiting } from "./tauri-mock.ts";
import { pickOption } from "./select.ts";
import { expectHint } from "./tooltip.ts";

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

/** `E2E_SCREENSHOTS=1` keeps a picture of the screen in ui/test-results/. */
async function shot(page: import("@playwright/test").Page, name: string) {
  if (!process.env.E2E_SCREENSHOTS) return;
  await page.screenshot({ path: test.info().outputPath(`${name}.png`) });
}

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
  // The shell's title row is the only title: the page does not repeat it inside the card.
  await expect(page.getByRole("heading", { name: "Releases", exact: true })).toHaveCount(1);
  await shot(page, "releases-list");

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

  // GitHub took the draft: it follows its real id in the open composer, still a draft.
  const savedDraft = {
    ...pendingDraft,
    node_id: "RE_2",
    database_id: "2",
    updated_at: "2026-12-10T11:00:00Z",
    write: null,
  };
  await emit(page, "release-created-event", {
    temporary_id: "draft-release-1",
    node_id: "RE_2",
    database_id: "2",
  });
  await answer(page, "fetch", { ...SNAPSHOT, releases: [savedDraft] });
  await emit(page, "changed", { entity: "Releases", ids: ["draft-release-1", "RE_2"] });
  await expect(page.getByRole("heading", { name: "Edit release draft" })).toBeVisible();
  const composerBadge = page.locator('[aria-label="Release draft composer"] .release-badge').first();
  await expect(composerBadge).toHaveText("Draft");

  // Publish the saved draft: the reviewed revision and the tag commit its comparison showed.
  await page.getByRole("button", { name: "Publish release" }).click();
  await expect.poll(async () => (await calls(page, "publish_release")).map((c) => c.args)).toEqual([
    { releaseId: "RE_2", reviewedRevision: "2026-12-10T11:00:00Z", expectedTargetOid: "bbb2222" },
  ]);
  // Queued, not confirmed: nothing reads Published until GitHub's answer is in the cache.
  await expect(composerBadge).toHaveText("Draft");

  const publishedRel = {
    ...savedDraft,
    draft: false,
    published_at: "2026-12-10T12:00:00Z",
    updated_at: "2026-12-10T12:00:00Z",
  };
  await answer(page, "fetch", { ...SNAPSHOT, releases: [publishedRel] });
  await emit(page, "changed", { entity: "Releases", ids: ["RE_2"] });
  await expect(composerBadge).toHaveText("Published");
  await expect(page.getByRole("button", { name: "Publish release" })).toHaveCount(0);
});

/** An element's box, failing the test when it is not laid out. */
async function boxOf(locator: Locator) {
  const box = await locator.boundingBox();
  if (box === null) throw new Error("the element is not laid out");
  return box;
}

/**
 * The boxes drawn between `target` and the page card: every ancestor up to the card that has a
 * border or a background of its own.
 */
async function boxesUnderCard(target: Locator) {
  return target.evaluate((element) => {
    const boxes: string[] = [];
    let node = element.parentElement;
    for (; node !== null && !node.classList.contains("app-content"); node = node.parentElement) {
      const style = getComputedStyle(node);
      // A left edge alone is a divider between two panes, not a box.
      const bordered = [style.borderTopWidth, style.borderRightWidth, style.borderBottomWidth]
        .some((width) => parseFloat(width) > 0);
      if (bordered || style.backgroundColor !== "rgba(0, 0, 0, 0)") boxes.push(node.className);
    }
    // Failing to reach the card would pass the check for nothing.
    if (node === null) throw new Error("the page card was not found");
    return boxes;
  });
}

test("the release list and its empty state sit straight on the page card", async ({ page }) => {
  await mockIpc(page, { auth_state: true, sources: SOURCES, snapshot: SNAPSHOT });
  await page.goto("/");
  await expect(page.getByRole("region", { name: "Issue list" })).toBeVisible();
  await page.keyboard.press("g");
  await page.keyboard.press("r");
  const rows = page.getByRole("listbox", { name: "Releases and tags" }).getByRole("option");
  await expect(rows.first()).toBeVisible();
  expect(await boxesUnderCard(rows.first())).toEqual([]);
  // The open release too: only a divider parts it from the list.
  const title = page.getByRole("heading", { name: "Release v1.0.0" });
  await expect(title).toBeVisible();
  expect(await boxesUnderCard(title)).toEqual([]);
  const pane = page.locator(".release-detail-pane");
  await expect(pane).toHaveCSS("border-left-width", "1px");
  await expect(pane).toHaveCSS("border-left-color", await tokenRgb(page, "--border-subtle"));
  await shot(page, "releases-with-releases");

  await answer(page, "fetch", { ...SNAPSHOT, releases: [], tags: [] });
  await emit(page, "changed", { entity: "Releases", ids: ["RE_1"] });
  await emit(page, "changed", { entity: "Tags", ids: SNAPSHOT.tags.map((t) => t.key) });
  const empty = page.getByRole("region", { name: "No releases or tags yet" });
  await expect(empty).toBeVisible();
  expect(await boxesUnderCard(empty)).toEqual([]);
  // Still centered in the list area, under the header's buttons.
  const area = await boxOf(page.locator(".releases-layout"));
  const box = await boxOf(empty);
  expect(Math.abs(box.x + box.width / 2 - (area.x + area.width / 2))).toBeLessThanOrEqual(1);
  expect(Math.abs(box.y + box.height / 2 - (area.y + area.height / 2))).toBeLessThanOrEqual(1);
  await shot(page, "releases-empty");
});

test("with no releases or tags one empty state shows, and a loading comparison stays in the detail", async ({
  page,
}) => {
  await mockIpc(page, {
    auth_state: true,
    sources: SOURCES,
    snapshot: { ...SNAPSHOT, releases: [], tags: [] },
    request_release_comparison: {
      cache_key: "k",
      repo: "kuxyy/pard",
      base_tag: null,
      base_release_id: null,
      base_oid: null,
      target_ref: "v2.0.0",
      target_oid: "main",
      milestone_id: null,
      commits: [],
      merged_prs: [],
      closed_issues: [],
      milestone_candidates: [],
      coverage: { kind: "Complete" },
      status: { state: "Loading" },
      next_cursor: null,
      updated_at: "",
    },
  });
  await page.goto("/");
  await expect(page.getByRole("region", { name: "Issue list" })).toBeVisible();
  await page.keyboard.press("g");
  await page.keyboard.press("r");
  const screen = page.getByRole("region", { name: "Releases", exact: true });
  await expect(screen).toBeVisible();
  // Before: the list's and the detail's empty states were drawn on top of each other.
  await expect(screen.locator(".empty-state")).toHaveCount(1);
  await expect(page.getByRole("region", { name: "No releases or tags yet" })).toBeVisible();

  await page.keyboard.press("t");
  await page.getByLabel("Tag name").fill("v2.0.0");
  await page.getByLabel("Target commit or branch").fill("main");
  const loading = page.getByRole("region", { name: "Loading comparison" });
  await expect(loading).toBeVisible();
  // The loading state sits under the composer, never over its fields.
  const pane = await boxOf(page.locator(".release-detail-pane"));
  const box = await boxOf(loading);
  const fields = await boxOf(page.getByLabel("Release notes (Markdown)"));
  expect(box.x).toBeGreaterThanOrEqual(pane.x);
  expect(box.y).toBeGreaterThan(fields.y + fields.height);
});

test("release rows read short dates, actions keep their gap, Esc is hinted where it acts, long content wraps", async ({
  page,
}) => {
  const LONG = "Investigate why the background sync loop keeps re-reading the Project items after a confirmed write";
  const draft = {
    ...SNAPSHOT.releases[0],
    node_id: "RE_9",
    tag_name: "v1.1.0",
    name: "Next",
    draft: true,
    published_at: null,
    created_at: "2026-12-05T12:00:00Z",
    body: `**Full Changelog**: ${"https://github.com/kuxyy/pard/compare/v1.0.0...v1.1.0".repeat(3)}`,
  };
  await page.setViewportSize({ width: 720, height: 760 });
  await mockIpc(page, {
    auth_state: true,
    sources: SOURCES,
    snapshot: { ...SNAPSHOT, releases: [draft, SNAPSHOT.releases[0]] },
    request_release_comparison: {
      cache_key: "k",
      repo: "kuxyy/pard",
      base_tag: "v1.0.0",
      base_release_id: "RE_1",
      base_oid: "aaa1111",
      target_ref: "v1.1.0",
      target_oid: "bbb2222",
      milestone_id: null,
      commits: [],
      merged_prs: [
        { node_id: "PR_1", number: 1300, title: LONG, author_login: "someone-with-a-long-login", merged_at: "", html_url: "" },
      ],
      closed_issues: [],
      milestone_candidates: [],
      coverage: { kind: "Complete" },
      status: { state: "Complete" },
      next_cursor: null,
      updated_at: "",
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
        body: "## What's Changed",
      },
    },
  });
  await page.goto("/");
  await expect(page.getByRole("region", { name: "Issue list" })).toBeVisible();
  await page.keyboard.press("g");
  await page.keyboard.press("r");
  const row = page.getByRole("option", { name: /Next/ });
  await expect(row).toBeVisible();
  // Before: the raw timestamp, 2026-12-05T12:00:00Z.
  await expect(row).toContainText(/Dec 5/);
  await expect(row).not.toContainText("T12:00:00Z");

  // The badge is a neutral pill: its state is the dot's color alone.
  const badge = row.locator(".release-badge");
  await expect(badge).toHaveCSS("border-top-color", await tokenRgb(page, "--border-default"));
  await expect(badge).toHaveCSS("color", await tokenRgb(page, "--text-secondary"));
  const dot = await badge.evaluate((el) => getComputedStyle(el, "::before").backgroundColor);
  expect(dot).toBe(await tokenRgb(page, "--status-in-progress"));
  await shot(page, "releases-draft");

  // Before: the badge, Edit draft and Publish release touched (their row had no layout rule).
  const edit = await boxOf(page.getByRole("button", { name: /Edit draft/ }));
  const publish = await boxOf(page.getByRole("button", { name: "Publish release" }));
  const sameLine = Math.abs(edit.y - publish.y) < 2;
  expect(sameLine ? publish.x - (edit.x + edit.width) : publish.y - (edit.y + edit.height)).toBeGreaterThanOrEqual(8);

  // Long notes and long PR rows wrap inside the detail instead of running out of it.
  const pane = page.locator(".release-detail-pane");
  expect(await pane.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  const author = await boxOf(page.getByText("someone-with-a-long-login"));
  expect(author.height).toBeLessThan(24);

  // At this width the composer's paired fields stack instead of squeezing their labels.
  await page.keyboard.press("e");
  const tag = await boxOf(page.getByLabel("Tag name"));
  const target = await boxOf(page.getByLabel("Target commit or branch"));
  expect(target.y).toBeGreaterThan(tag.y + tag.height);

  // Esc dismisses the preview first: the hint sits on Dismiss, then back on Close.
  const close = page.getByRole("main").getByRole("button", { name: /^Close/ });
  await expectHint(page, close, "CloseEsc");
  await page.keyboard.press("n");
  const dismiss = page.getByRole("button", { name: /^Dismiss/ });
  await expectHint(page, dismiss, "DismissEsc");
  // While the preview is open, Close has no key and so no tooltip, even focused from the keyboard.
  await close.focus();
  await expect(close).toBeFocused();
  await expect(page.getByRole("tooltip")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(page.getByLabel("Generated notes preview")).toBeHidden();
  await expectHint(page, close, "CloseEsc");
});

const DRAFT = {
  ...SNAPSHOT.releases[0],
  node_id: "RE_D",
  database_id: "5",
  tag_name: "v1.1.0",
  target_commitish: "bbb2222",
  name: "v1.1.0",
  body: "Draft body",
  draft: true,
  published_at: null,
  updated_at: "2026-12-11T00:00:00Z",
  html_url: "https://github.com/kuxyy/pard/releases/tag/untagged-5",
};

const NOTES = {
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
};

async function openDraft(page: import("@playwright/test").Page) {
  await mockIpc(page, {
    auth_state: true,
    sources: SOURCES,
    snapshot: { ...SNAPSHOT, releases: [DRAFT, SNAPSHOT.releases[0]] },
    request_release_notes: NOTES,
    edit_release_draft: true,
    publish_release: null,
  });
  await page.goto("/");
  await expect(page.getByRole("region", { name: "Issue list" })).toBeVisible();
  await page.keyboard.press("g");
  await page.keyboard.press("r");
  const list = page.getByRole("listbox", { name: "Releases and tags" });
  await expect(list).toBeVisible();
  for (let i = 0; i < 4; i++) {
    const selected = await list.getByRole("option", { selected: true }).textContent();
    if (selected?.includes("Draft")) break;
    await page.keyboard.press("j");
  }
  await expect(list.getByRole("option", { selected: true })).toContainText("Draft");
}

async function showDraft(page: import("@playwright/test").Page, write: unknown) {
  await answer(page, "fetch", { ...SNAPSHOT, releases: [{ ...DRAFT, write }, SNAPSHOT.releases[0]] });
  await emit(page, "changed", { entity: "Releases", ids: ["RE_D"] });
}

test("E saves only the changed fields, Apply notes fills title and notes, and Publish sends the reviewed revision", async ({
  page,
}) => {
  await openDraft(page);
  await page.keyboard.press("e");
  const notes = page.getByLabel("Release notes (Markdown)");
  await expect(notes).toHaveValue("Draft body");

  await notes.fill("Edited body");
  await page.getByRole("button", { name: "Save draft" }).click();
  await expect.poll(async () => (await calls(page, "edit_release_draft")).map((c) => c.args)).toEqual([
    { releaseId: "RE_D", tagName: null, targetCommitish: null, name: null, body: "Edited body", prerelease: null },
  ]);

  await page.getByRole("button", { name: /Generate notes/ }).click();
  await expect(page.getByLabel("Generated notes preview")).toContainText("Add releases screen (#12)");
  await page.getByRole("button", { name: "Apply notes" }).click();
  await expect(page.getByLabel("Generated notes preview")).toBeHidden();
  await expect(page.getByLabel("Release title")).toHaveValue("Generated v1.1.0");
  await expect(notes).toHaveValue("## What's Changed\n* Add releases screen (#12)");
  await page.getByRole("button", { name: "Save draft" }).click();
  await expect.poll(async () => (await calls(page, "edit_release_draft")).map((c) => c.args)[1]).toEqual({
    releaseId: "RE_D",
    tagName: null,
    targetCommitish: null,
    name: "Generated v1.1.0",
    body: "## What's Changed\n* Add releases screen (#12)",
    prerelease: null,
  });

  await page.getByRole("button", { name: "Publish release" }).click();
  await expect.poll(async () => (await calls(page, "publish_release")).map((c) => c.args)).toEqual([
    { releaseId: "RE_D", reviewedRevision: "2026-12-11T00:00:00Z", expectedTargetOid: "bbb2222" },
  ]);
});

test("a conflict shows both versions and blocks Publish; Publishing, Reconciling and Retrying are named", async ({
  page,
}) => {
  await openDraft(page);
  await page.keyboard.press("e");
  await showDraft(page, {
    state: "Conflict",
    fields: ["body"],
    remote_tag_name: "v1.1.0",
    remote_target_commitish: "bbb2222",
    remote_name: "v1.1.0",
    remote_body: "Body edited on GitHub",
    remote_prerelease: false,
    remote_updated_at: "2026-12-11T01:00:00Z",
    local_tag_name: "v1.1.0",
    local_target_commitish: "bbb2222",
    local_name: "v1.1.0",
    local_body: "Edited in pard",
    local_prerelease: false,
  });
  const conflict = page.getByRole("alert", { name: "Release edit conflict" });
  await expect(conflict).toContainText("Body edited on GitHub");
  await expect(conflict).toContainText("Edited in pard");
  await shot(page, "releases-conflict");
  await expect(page.getByRole("button", { name: "Publish release" })).toBeDisabled();

  await showDraft(page, { state: "Publishing" });
  await expect(conflict).toBeHidden();
  await expect(page.getByRole("button", { name: "Publish release" })).toBeDisabled();

  // Esc closes the composer; the draft's row shows each state by name.
  await page.keyboard.press("Escape");
  await showDraft(page, { state: "Unconfirmed", reason: "No answer from GitHub; checking the release" });
  await expect(page.locator(".release-header-actions .release-badge.unconfirmed")).toHaveText("Reconciling");
  await expect(page.getByRole("alert").filter({ hasText: "checking the release" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Publish release" })).toBeEnabled();

  await showDraft(page, { state: "Retrying", error: "could not reach GitHub" });
  await expect(page.locator(".release-header-actions .release-badge.retrying")).toHaveText("Retrying");
  await expect(page.getByRole("alert").filter({ hasText: "could not reach GitHub" })).toBeVisible();
});

test("a refused publish says why, and the keyboard keeps moving the list after the composer closes", async ({
  page,
}) => {
  await openDraft(page);
  await answer(page, "publish_release", failure("The draft changed on GitHub"));
  await page.getByRole("button", { name: "Publish release" }).click();
  await expect(page.getByRole("alert").filter({ hasText: "The draft changed on GitHub" })).toBeVisible();

  await page.keyboard.press("e");
  await expect(page.getByLabel("Release notes (Markdown)")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByLabel("Release notes (Markdown)")).toBeHidden();
  const list = page.getByRole("listbox", { name: "Releases and tags" });
  const before = await list.getByRole("option", { selected: true }).textContent();
  await page.keyboard.press("j");
  await expect(list.getByRole("option", { selected: true })).not.toHaveText(before ?? "");
  // The refusal belonged to the draft: another row does not show it.
  await expect(page.getByRole("alert").filter({ hasText: "The draft changed on GitHub" })).toBeHidden();
});

/** A finished comparison of `target_oid`, with one merged PR titled `prTitle`. */
function comparisonOf(targetOid: string, prTitle: string) {
  return {
    cache_key: `k-${targetOid}`,
    repo: "kuxyy/pard",
    base_tag: null,
    base_release_id: null,
    base_oid: null,
    target_ref: targetOid,
    target_oid: targetOid,
    milestone_id: null,
    commits: [],
    merged_prs: [{ node_id: `PR_${targetOid}`, number: 1, title: prTitle, author_login: "kuxyy", merged_at: "", html_url: "" }],
    closed_issues: [],
    milestone_candidates: [],
    coverage: { kind: "Complete" },
    status: { state: "Complete" },
    next_cursor: null,
    updated_at: "",
  };
}

test("a tag that moved after its comparison was reviewed blocks Publish until the update is reviewed", async ({ page }) => {
  await openDraft(page);
  const publish = page.getByRole("button", { name: "Publish release" });
  await expect(publish).toBeEnabled();

  // The cache learns that v1.1.0 now points at another commit.
  const moved = SNAPSHOT.tags.map((t) => (t.name === "v1.1.0" ? { ...t, commit_oid: "ccc3333" } : t));
  await answer(page, "fetch", { ...SNAPSHOT, releases: [DRAFT, SNAPSHOT.releases[0]], tags: moved });
  await emit(page, "changed", { entity: "Tags", ids: ["kuxyy/pard:v1.1.0"] });
  const notice = page.getByRole("alert", { name: "Release target moved" });
  await expect(notice).toContainText("v1.1.0 moved from bbb2222 to ccc3333");
  await expect(publish).toBeDisabled();
  await publish.click({ force: true });
  expect(await calls(page, "publish_release")).toHaveLength(0);

  // The updated comparison is the one shown; once reviewed, Publish sends its commit.
  await expect(page.getByLabel("Comparison preview")).toContainText("(ccc3333)");
  await notice.getByRole("button", { name: "I reviewed the updated comparison" }).click();
  await expect(notice).toBeHidden();
  await publish.click();
  await expect.poll(async () => (await calls(page, "publish_release")).map((c) => c.args)).toEqual([
    { releaseId: "RE_D", reviewedRevision: "2026-12-11T00:00:00Z", expectedTargetOid: "ccc3333" },
  ]);
});

test("an edit pard could not keep on disk says so, and the next kept edit clears it", async ({ page }) => {
  await openDraft(page);
  await answer(page, "save_local_release_draft", failure("disk is full"));
  await page.keyboard.press("e");
  const notes = page.getByLabel("Release notes (Markdown)");
  await notes.fill("Edited body");
  const problem = page.getByRole("alert").filter({ hasText: "Could not keep this edit in pard: disk is full" });
  await expect(problem).toBeVisible();
  await expect(notes).toHaveValue("Edited body");

  await answer(page, "save_local_release_draft", null);
  await notes.fill("Edited body again");
  await expect(problem).toBeHidden();
});

test("a comparison asked for another selection is never shown, even when it answers late", async ({ page }) => {
  await mockIpc(page, {
    auth_state: true,
    sources: SOURCES,
    snapshot: SNAPSHOT,
    request_release_comparison: byArg("request.target_oid", {
      aaa1111: deferred("compare-aaa"),
      bbb2222: comparisonOf("bbb2222", "Add releases screen"),
    }),
    get_release_comparison: deferred("refresh"),
  });
  await page.goto("/");
  await expect(page.getByRole("region", { name: "Issue list" })).toBeVisible();
  await page.keyboard.press("g");
  await page.keyboard.press("r");
  const list = page.getByRole("listbox", { name: "Releases and tags" });
  await expect(list.getByRole("option", { selected: true })).toContainText("Release v1.0.0");
  const preview = page.getByLabel("Comparison preview");

  // v1.1.0's comparison shows; back on v1.0.0, whose comparison is not in yet, it goes at once.
  await page.keyboard.press("j");
  await expect(preview).toContainText("Add releases screen");
  await page.keyboard.press("k");
  await expect(list.getByRole("option", { selected: true })).toContainText("Release v1.0.0");
  await expect(preview).not.toContainText("Add releases screen");

  // A refresh asked while v1.0.0 was shown answers after the selection moved on: dropped.
  await emit(page, "changed", { entity: "ReleaseComparisons", ids: [] });
  await expect.poll(() => waiting(page, "refresh")).toBe(1);
  await page.keyboard.press("j");
  await expect(preview).toContainText("Add releases screen");
  await settle(page, "refresh", comparisonOf("aaa1111", "Stale comparison"));
  await settle(page, "compare-aaa", comparisonOf("aaa1111", "Stale comparison"));
  await expect(preview).toContainText("Add releases screen");
  await expect(preview).not.toContainText("Stale comparison");
});

test("a notes request that fails after the selection changed leaves the new form alone", async ({ page }) => {
  await openDraft(page);
  await answer(page, "request_release_notes", deferred("notes"));
  await page.keyboard.press("e");
  await page.keyboard.press("n");
  await expect.poll(() => waiting(page, "notes")).toBe(1);
  // Another previous tag: a new selection, so the request in flight no longer belongs to the form.
  await pickOption(page.getByLabel("Previous tag (for comparison & notes)"), "None (first release)");
  await settle(page, "notes", failure("GitHub could not generate notes"));
  await page.getByLabel("Release title").fill("Still mine");
  await expect(page.getByRole("alert").filter({ hasText: "GitHub could not generate notes" })).toHaveCount(0);
});

test("words standing in for a missing tag stay in the UI font; code and git keep the mono one", async ({ page }) => {
  const draft = { ...SNAPSHOT.releases[0], tag_name: "", name: "Untagged draft", draft: true, published_at: null };
  await mockIpc(page, {
    auth_state: true,
    sources: SOURCES,
    snapshot: { ...SNAPSHOT, releases: [draft], tags: [] },
  });
  await page.goto("/");
  await expect(page.getByRole("region", { name: "Issue list" })).toBeVisible();
  await page.keyboard.press("g");
  await page.keyboard.press("r");
  const screen = page.getByRole("region", { name: "Releases", exact: true });
  const words = screen.getByText("No tag", { exact: true });
  // The list row and the detail.
  await expect(words).toHaveCount(2);
  for (const text of await words.all()) await expect(text).not.toHaveCSS("font-family", /Mono/);
  await expect(screen.getByText("main", { exact: true }).first()).toHaveCSS("font-family", /Mono/);
});
