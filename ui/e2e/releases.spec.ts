import { expect, test, type Locator } from "@playwright/test";
import { answer, byArg, calls, deferred, emit, failure, mockIpc, settle, tokenRgb, waiting } from "./tauri-mock.ts";
import { pickOption } from "./select.ts";
import { expectHint } from "./tooltip.ts";

const SOURCES = { repos: ["kuxyy/pard"] };

const SNAPSHOT = {
  issues: [],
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
  await page.screenshot({ path: test.info().outputPath(`${name}.png`), animations: "disabled" });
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
  // The notes are Markdown, shown as rich text: a heading and a list item, with no `##` left.
  await expect(page.getByLabel("Generated notes preview").getByRole("heading", { name: "What's Changed" })).toBeVisible();
  await expect(page.getByLabel("Generated notes preview").locator("li")).toHaveCount(1);
  await expect(page.getByLabel("Generated notes preview")).not.toContainText("##");
  await page.getByRole("button", { name: "Dismiss" }).click();
  await expect(page.getByLabel("Generated notes preview")).toBeHidden();
  // The notes are typed in the Markdown editor, not a plain text box.
  await expect(page.getByLabel("Release notes (Markdown)")).toHaveClass(/cm-content/);
  await expect(page.getByLabel("Release notes (Markdown)")).toHaveText("My handcrafted release notes", { useInnerText: true });

  // Send the draft -> verify Pending, Rejected, and Published states are distinct.
  await page.getByRole("button", { name: "Send draft to remote" }).click();
  const createCalls = await calls(page, "create_release_draft");
  expect(createCalls.length).toBe(1);
  const draftId = String((createCalls[0]?.args as { temporaryId: string }).temporaryId);

  const pendingDraft = {
    ...SNAPSHOT.releases[0],
    node_id: draftId,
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
  await emit(page, "changed", { entity: "Releases", ids: [draftId] });
  await expect(page.locator(".release-badge.pending").first()).toHaveText("Pending");

  // Rejected state (retains editable input and shows distinct Rejected badge + reason).
  const rejectedDraft = {
    ...pendingDraft,
    write: { state: "Rejected", reason: "Tag already exists" },
  };
  await answer(page, "fetch", { ...SNAPSHOT, releases: [rejectedDraft] });
  await emit(page, "changed", { entity: "Releases", ids: [draftId] });
  await expect(page.locator(".release-badge.rejected").first()).toHaveText("Rejected");
  await expect(page.getByText("Tag already exists")).toBeVisible();
  await expect(page.getByLabel("Release notes (Markdown)")).toHaveText("My handcrafted release notes", { useInnerText: true });

  // GitHub took the draft: it follows its real id in the open composer, still a draft.
  const savedDraft = {
    ...pendingDraft,
    node_id: "RE_2",
    database_id: "2",
    updated_at: "2026-12-10T11:00:00Z",
    write: null,
  };
  await emit(page, "release-created-event", {
    temporary_id: draftId,
    node_id: "RE_2",
    database_id: "2",
  });
  await answer(page, "fetch", { ...SNAPSHOT, releases: [savedDraft] });
  await emit(page, "changed", { entity: "Releases", ids: [draftId, "RE_2"] });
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
    // A pane painted in the card's own color (an opaque layer for smooth scrolling) draws no box.
    const card = element.closest(".app-main");
    const cardColor = card === null ? "" : getComputedStyle(card).backgroundColor;
    let node = element.parentElement;
    for (; node !== null && !node.classList.contains("app-content"); node = node.parentElement) {
      const style = getComputedStyle(node);
      // A left edge alone is a divider between two panes, not a box.
      const bordered = [style.borderTopWidth, style.borderRightWidth, style.borderBottomWidth]
        .some((width) => parseFloat(width) > 0);
      const filled = style.backgroundColor !== "rgba(0, 0, 0, 0)" && style.backgroundColor !== cardColor;
      if (bordered || filled) boxes.push(node.className);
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
  await expect(notes).toHaveText("Draft body", { useInnerText: true });

  await notes.fill("Edited body");
  // What was typed is not on GitHub yet: publishing now would leave it out.
  await expect(page.getByRole("button", { name: "Publish release" })).toBeDisabled();
  await page.getByRole("button", { name: "Send draft to remote" }).click();
  await expect.poll(async () => (await calls(page, "edit_release_draft")).map((c) => c.args)).toEqual([
    { releaseId: "RE_D", tagName: null, targetCommitish: null, name: null, body: "Edited body", prerelease: null },
  ]);

  await page.getByRole("button", { name: /Generate notes/ }).click();
  await expect(page.getByLabel("Generated notes preview")).toContainText("Add releases screen (#12)");
  await page.getByRole("button", { name: "Apply notes" }).click();
  await expect(page.getByLabel("Generated notes preview")).toBeHidden();
  await expect(page.getByLabel("Release title")).toHaveValue("Generated v1.1.0");
  await expect(notes).toHaveText("What's Changed\n* Add releases screen (#12)", { useInnerText: true });
  // The editor hides the heading's `##` while the cursor is elsewhere; the source keeps it.
  await expect(notes.locator(".md-h2")).toContainText("What's Changed");
  await page.getByRole("button", { name: "Send draft to remote" }).click();
  await expect.poll(async () => (await calls(page, "edit_release_draft")).map((c) => c.args)[1]).toEqual({
    releaseId: "RE_D",
    tagName: null,
    targetCommitish: null,
    name: "Generated v1.1.0",
    body: "## What's Changed\n* Add releases screen (#12)",
    prerelease: null,
  });

  // Sent: the draft shows the new text, and Publish is open again.
  const sent = { ...DRAFT, name: "Generated v1.1.0", body: "## What's Changed\n* Add releases screen (#12)" };
  await answer(page, "fetch", { ...SNAPSHOT, releases: [sent, SNAPSHOT.releases[0]] });
  await emit(page, "changed", { entity: "Releases", ids: ["RE_D"] });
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
  await expect(notes).toHaveText("Edited body", { useInnerText: true });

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

interface Kept {
  draft_id: string;
  repo: string;
  tag_name: string;
  target_commitish: string;
  name: string;
  body: string;
  prerelease: boolean;
  base_tag: string | null;
  milestone_id: string | null;
  saved_at: string;
}

const KEPT: Kept = {
  draft_id: "draft-release-kept",
  repo: "kuxyy/pard",
  tag_name: "v1.1.0",
  target_commitish: "bbb2222",
  name: "Winter release",
  body: "Half written notes",
  prerelease: true,
  base_tag: "v1.0.0",
  milestone_id: null,
  saved_at: "2026-12-16T10:00:00Z",
};

async function openReleases(page: import("@playwright/test").Page, kept: Kept[], releases: unknown[] = SNAPSHOT.releases) {
  await mockIpc(page, {
    auth_state: true,
    sources: SOURCES,
    snapshot: { ...SNAPSHOT, releases },
    local_release_drafts: kept,
    edit_release_draft: true,
  });
  await page.goto("/");
  await expect(page.getByRole("region", { name: "Issue list" })).toBeVisible();
  await page.keyboard.press("g");
  await page.keyboard.press("r");
  const list = page.getByRole("listbox", { name: "Releases and tags" });
  await expect(list).toBeVisible();
  return list;
}

/** What pard was told to keep, in order. */
async function saves(page: import("@playwright/test").Page): Promise<Kept[]> {
  return (await calls(page, "save_local_release_draft")).map((c) => (c.args as { draft: Kept }).draft);
}

/** Answers the list as the engine would after `kept`, the last one typed in first. */
async function engineKeeps(page: import("@playwright/test").Page, kept: Kept[]) {
  await answer(page, "local_release_drafts", kept.map((draft) => ({ ...draft, saved_at: KEPT.saved_at })));
}

test("a draft is kept as it is typed and listed on top, and each new one is apart from the others", async ({ page }) => {
  const list = await openReleases(page, []);
  await page.keyboard.press("t");
  const notes = page.getByLabel("Release notes (Markdown)");
  // Opened and not typed in: nothing to keep yet.
  expect(await saves(page)).toEqual([]);
  await notes.fill("First");
  await expect.poll(async () => (await saves(page)).length).toBe(1);
  const [first] = await saves(page);
  if (first === undefined) throw new Error("nothing was kept");
  await engineKeeps(page, [first]);
  await notes.press("End");
  await notes.pressSequentially("!");
  await expect.poll(async () => (await saves(page)).at(-1)).toMatchObject({ draft_id: first.draft_id, body: "First!" });
  await expect(list.getByRole("option").first()).toContainText("Not sent to GitHub");
  // The draft being edited is the row that is lit, and the composer says where the text is.
  await expect(list.getByRole("option", { selected: true })).toContainText("Not sent to GitHub");
  await expect(page.getByText("Saved in pard, not on GitHub")).toBeVisible();
  await shot(page, "releases-unsent-composer");
  expect(await calls(page, "create_release_draft")).toHaveLength(0);

  // Closing leaves the selection on it; a second draft is another one.
  await page.keyboard.press("Escape");
  await expect(notes).toBeHidden();
  await expect(list.getByRole("option", { selected: true })).toContainText("Not sent to GitHub");
  await page.keyboard.press("m");
  await notes.fill("Second");
  await expect.poll(async () => (await saves(page)).at(-1)?.body).toBe("Second");
  expect((await saves(page)).at(-1)?.draft_id).not.toBe(first.draft_id);
});

test("an unsent draft opens again with everything typed, by click or E, and is sent under its own id", async ({ page }) => {
  const list = await openReleases(page, [KEPT]);
  const row = list.getByRole("option", { name: /Winter release/ });
  await expect(list.getByRole("option").first()).toContainText("Winter release");
  await expect(row).toHaveAttribute("aria-selected", "true");
  await expect(page.locator(".release-body")).toHaveText("Half written notes");
  await shot(page, "releases-unsent-list");

  await page.keyboard.press("e");
  const notes = page.getByLabel("Release notes (Markdown)");
  await expect(notes).toHaveText("Half written notes", { useInnerText: true });
  await page.keyboard.press("Escape");
  await expect(notes).toBeHidden();

  await row.click();
  await expect(notes).toHaveText("Half written notes", { useInnerText: true });
  await expect(page.getByLabel("Tag name")).toHaveValue("v1.1.0");
  await expect(page.getByLabel("Release title")).toHaveValue("Winter release");
  await expect(page.getByLabel("Mark as pre-release")).toBeChecked();
  // A click on the row of the draft being edited leaves what was typed alone.
  await notes.fill("Newer than the list");
  await row.click();
  await expect(notes).toHaveText("Newer than the list", { useInnerText: true });

  await page.getByRole("button", { name: "Send draft to remote" }).click();
  await expect.poll(async () => (await calls(page, "create_release_draft")).map((c) => c.args)).toEqual([
    {
      temporaryId: KEPT.draft_id,
      repo: "kuxyy/pard",
      tagName: "v1.1.0",
      targetCommitish: "bbb2222",
      name: "Winter release",
      body: "Newer than the list",
      prerelease: true,
    },
  ]);
});

test("Discard asks first: Esc keeps the draft and the composer, Discard drops only that draft", async ({ page }) => {
  const other = { ...KEPT, draft_id: "draft-release-other", name: "Spring release" };
  const list = await openReleases(page, [KEPT, other]);
  await list.getByRole("option", { name: /Winter release/ }).click();
  await page.getByRole("button", { name: "Discard", exact: true }).click();
  const ask = page.getByRole("alertdialog", { name: "Discard this draft?" });
  await expect(ask).toContainText("Only pard has it, so its text is lost.");
  await expect(ask.getByRole("button", { name: "Cancel" })).toBeFocused();
  await shot(page, "releases-discard");
  // The question holds the app's keys: G I would leave the page.
  await page.keyboard.press("g");
  await page.keyboard.press("i");
  await expect(ask).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(ask).toBeHidden();
  await expect(page.getByLabel("Release title")).toHaveValue("Winter release");
  expect(await calls(page, "discard_release_draft")).toHaveLength(0);

  await page.getByRole("button", { name: "Discard", exact: true }).click();
  await answer(page, "local_release_drafts", [other]);
  await ask.getByRole("button", { name: "Discard" }).click();
  await expect.poll(async () => (await calls(page, "discard_release_draft")).map((c) => c.args)).toEqual([
    { repo: "kuxyy/pard", releaseId: KEPT.draft_id },
  ]);
  await expect(page.getByLabel("Release title")).toBeHidden();
  await expect(list.getByRole("option", { name: /Winter release/ })).toHaveCount(0);
  await expect(list.getByRole("option", { name: /Spring release/ })).toBeVisible();
});

test("text typed over a draft on GitHub and not sent is marked, opens again, and holds Publish until sent or discarded", async ({
  page,
}) => {
  const typed = { ...KEPT, draft_id: "RE_D", name: DRAFT.name, body: "Typed and not sent", prerelease: false };
  const list = await openReleases(page, [typed], [DRAFT, SNAPSHOT.releases[0]]);
  const row = list.getByRole("option", { name: /Unsent changes/ });
  await expect(row).toHaveCount(1);
  await expect(row).toHaveAttribute("aria-selected", "true");
  await expect(page.getByText("changes saved in pard that GitHub does not have")).toBeVisible();
  await expect(page.getByRole("button", { name: "Publish release" })).toBeDisabled();
  await shot(page, "releases-unsent-changes");

  await page.keyboard.press("e");
  await expect(page.getByLabel("Release notes (Markdown)")).toHaveText("Typed and not sent", { useInnerText: true });
  await page.getByRole("button", { name: "Discard changes" }).click();
  const ask = page.getByRole("alertdialog", { name: "Discard your changes?" });
  await expect(ask).toContainText("The draft on GitHub stays as it is.");
  await answer(page, "local_release_drafts", []);
  await ask.getByRole("button", { name: "Discard" }).click();
  await expect(row).toHaveCount(0);
  await expect(page.locator(".release-body")).toHaveText("Draft body");
  await expect(page.getByRole("button", { name: "Publish release" })).toBeEnabled();

  // A send GitHub answers while nothing is typed: the list follows what the engine kept.
  await answer(page, "local_release_drafts", [typed]);
  await emit(page, "changed", { entity: "Releases", ids: ["RE_D"] });
  await expect(row).toHaveCount(1);
});

test("edits are kept one after the other, and one typed while the draft is sent moves to its real id", async ({ page }) => {
  await openReleases(page, [KEPT]);
  await page.keyboard.press("e");
  const notes = page.getByLabel("Release notes (Markdown)");
  await answer(page, "save_local_release_draft", deferred("save"));
  await notes.fill("a");
  await notes.fill("ab");
  // The second waits for the first: they can never land in the other order.
  await expect.poll(() => waiting(page, "save")).toBe(1);
  expect((await saves(page)).map((d) => d.body)).toEqual(["a"]);
  await answer(page, "save_local_release_draft", null);
  await settle(page, "save", null);
  await expect.poll(async () => (await saves(page)).map((d) => d.body)).toEqual(["a", "ab"]);

  await page.getByRole("button", { name: "Send draft to remote" }).click();
  const sending = { ...DRAFT, node_id: KEPT.draft_id, name: KEPT.name, body: "ab", prerelease: true, write: { state: "Pending" } };
  await answer(page, "fetch", { ...SNAPSHOT, releases: [sending, SNAPSHOT.releases[0]] });
  await emit(page, "changed", { entity: "Releases", ids: [KEPT.draft_id] });
  await expect(page.locator(".release-badge.pending").first()).toBeVisible();
  await notes.fill("ab, and more");
  await emit(page, "release-created-event", { temporary_id: KEPT.draft_id, node_id: "RE_9", database_id: "9" });
  await expect.poll(async () => (await saves(page)).at(-1)).toMatchObject({ draft_id: "RE_9", body: "ab, and more" });
  await expect.poll(async () => (await calls(page, "discard_release_draft")).map((c) => c.args)).toEqual([
    { repo: "kuxyy/pard", releaseId: KEPT.draft_id },
  ]);
  await expect(notes).toHaveText("ab, and more", { useInnerText: true });
});

test("the hint bar names the keys the Releases page handles, and the composer's while it is open", async ({ page }) => {
  await page.setViewportSize({ width: 950, height: 1042 });
  const hints = page.locator(".hint-bar .hint");
  const draft = { ...SNAPSHOT.releases[0], node_id: "RE_9", tag_name: "v1.1.0", name: "Next", draft: true, published_at: null };
  await openReleases(page, [], [draft]);
  // A draft row can be edited; the page says so, and says what the other keys do.
  await expect(hints).toHaveText(["JK move", "T draft from tag", "M draft from milestone", "E edit draft"]);
  await shot(page, "releases-hints");

  // A published release cannot: no `E`.
  await openReleases(page, [], SNAPSHOT.releases);
  await expect(hints).toHaveText(["JK move", "T draft from tag", "M draft from milestone"]);

  // The composer has its own: notes and close.
  await page.keyboard.press("m");
  await expect(page.getByRole("heading", { name: "New release draft" })).toBeVisible();
  await expect(hints).toHaveText(["N notes", "Esc close"]);
});
