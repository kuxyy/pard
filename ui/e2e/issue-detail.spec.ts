import { expect, test, type Page } from "@playwright/test";
import {
  AGENT_COMMENT,
  answer,
  AVATAR,
  calls,
  commentView,
  EMPTY_SNAPSHOT,
  emit,
  issueView,
  manySnapshot,
  milestoneView,
  mockIpc,
  PARD_PLANNING,
  plannedView,
  planningView,
  tokenRgb,
  snap,
} from "./tauri-mock.ts";

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

const AVAILABLE = {
  repos: [{ full_name: "kuxyy/pard", private: false, archived: false }],
  projects: [{ id: "PVT_roadmap", title: "Roadmap", owner: "kuxyy", closed: false, repositories: [] }],
};

/** Signed in with kuxyy/pard (and the repositories given), with `snapshot` answering `snapshot`. */
function withSnapshot(page: Page, snapshot: unknown, repos: string[] = ["kuxyy/pard"], extra: Record<string, unknown> = {}) {
  return mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos, projects: [] },
    available_sources: AVAILABLE,
    set_sources: null,
    sign_out: null,
    snapshot,
    fetch: EMPTY_SNAPSHOT,
    ...extra,
  });
}

const RICH_BODY = [
  "## Why",
  "",
  "The sync loop **stalls** after a `RateLimited` read. See [the docs](https://github.com/kuxyy/pard).",
  "",
  "- Reads pause per scope",
  "- The Budget stretches intervals",
  "",
  "### Plan",
  "",
  "- [x] Reproduce with `FakeGithub`",
  "- [ ] Fix the scheduler",
  "",
  "| Limit | Target |",
  "|---|---|",
  "| REST | 1,500 |",
  "| GraphQL | 1,500 |",
  "",
  "```rust",
  "fn next_wake(&self) -> Instant {",
  "    self.due.min()",
  "}",
  "```",
  "",
  "<details><summary>Sync log</summary>",
  "",
  "Hidden **details** inside.",
  "",
  "</details>",
  "",
  "Press <kbd>Esc</kbd> to go back.",
  "",
  '<img src="x" onerror="window.__ranHtml = true">',
  "",
  "<script>window.__ranHtml = true</script>",
  "",
  "<style>body { display: none !important; }</style>",
  "",
  '<a href="javascript:window.__ranHtml=true" onclick="window.__ranHtml=true">bad link</a>',
].join("\n");

const SMALL = {
  ...EMPTY_SNAPSHOT,
  issues: [
    {
      ...plannedView(1, "Fix the sync loop", { status: ["In progress", "Started"], priority: "P0", effort: "M", milestone: [1, "v1"] }),
      body: RICH_BODY,
      labels: [
        { name: "bug", color: "d73a4a" },
        { name: "engine", color: "0e8a16" },
        { name: "no color", color: "" },
      ],
      assignees: [
        { login: "octocat", avatar_url: AVATAR },
        { login: "kuxyy", avatar_url: "" },
      ],
      updated_at: "2026-12-08T12:00:00Z",
      sub_issues: ["I_2", "I_99"],
      blocked_by: ["I_3"],
    },
    plannedView(2, "Write the list docs", { status: ["Todo", "Planned"], priority: "P2" }, { labels: [{ name: "docs", color: "0075ca" }], updated_at: "2026-12-07T00:00:00Z" }),
    plannedView(3, "Sync status bar", { status: ["Todo", "Planned"], priority: "P1" }, { updated_at: "2026-12-06T00:00:00Z" }),
    { ...issueView(4, "Old idea"), state: "Closed" },
  ],
  planning: [PARD_PLANNING],
  milestones: [milestoneView("kuxyy/pard", 1, "v1", "2026-12-10")],
};

const issues = (page: Page) => page.getByRole("listbox", { name: "Issues" });
const selected = (page: Page) => issues(page).locator('[role="option"][aria-selected="true"]');
const detail = (page: Page) => page.locator(".issue-detail");
const detailOf = (page: Page, key: string) => page.getByRole("region", { name: `Issue ${key}` });

/** The list order is: Todo #2, #3; In progress #1; Closed #4. Moves the focus to `#1` and opens it. */
async function openFirstIssue(page: Page) {
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
  await page.keyboard.press("j");
  await page.keyboard.press("j");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await page.keyboard.press("Enter");
  await expect(detailOf(page, "kuxyy/pard#1")).toBeVisible();
}

test("Enter opens the detail with the Markdown rendered and the fields on the side", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await openFirstIssue(page);
  const d = detailOf(page, "kuxyy/pard#1");
  await expect(issues(page)).toBeHidden();

  await expect(d.getByRole("heading", { level: 1, name: "Fix the sync loop" })).toBeVisible();
  await expect(d.locator(".detail-meta .state-badge")).toHaveText("Open");
  const body = d.getByLabel("Description");
  await expect(body.getByRole("heading", { level: 2, name: "Why" })).toBeVisible();
  await expect(body.locator("strong").first()).toHaveText("stalls");
  await expect(body.getByRole("table")).toContainText("GraphQL");
  await expect(body.getByRole("cell", { name: "1,500" }).first()).toBeVisible();
  await expect(body.locator("pre code")).toContainText("fn next_wake(&self) -> Instant {");
  const tasks = body.getByRole("checkbox");
  await expect(tasks).toHaveCount(2);
  await expect(tasks.first()).toBeChecked();
  await expect(tasks.last()).not.toBeChecked();
  await expect(body.getByRole("link", { name: "the docs" })).toHaveAttribute("href", "https://github.com/kuxyy/pard");
  // A link does not navigate the app's window.
  await body.getByRole("link", { name: "the docs" }).click();
  await expect(d).toBeVisible();
  expect(new URL(page.url()).pathname).toBe("/");

  const side = d.getByRole("complementary", { name: "Fields" });
  await expect(side).toContainText("StatusIn progress");
  await expect(side).toContainText("PriorityP0");
  await expect(side).toContainText("Labelsbugengineno color");
  await expect(side).toContainText("AssigneesoctocatKkuxyy");
  // Each label has a dot in its GitHub color; one without a color takes a muted token.
  const dots = side.locator(".label .label-dot");
  await expect(dots.nth(0)).toHaveCSS("background-color", "rgb(215, 58, 74)");
  await expect(dots.nth(1)).toHaveCSS("background-color", "rgb(14, 138, 22)");
  const muted = await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--text-muted").trim());
  const mutedRgb = await page.evaluate((c) => {
    const probe = document.createElement("span");
    probe.style.color = c;
    document.body.append(probe);
    const rgb = getComputedStyle(probe).color;
    probe.remove();
    return rgb;
  }, muted);
  await expect(dots.nth(2)).toHaveCSS("background-color", mutedRgb);
  // Assignees: the avatar, or the login's first letter without one, next to the login.
  const assignees = side.locator(".assignee");
  await expect(assignees.nth(0).locator("img.avatar")).toHaveAttribute("src", AVATAR);
  await expect(assignees.nth(1).locator(".avatar-initial")).toHaveText("K");
  await expect(side).toContainText("EstimateM");
  await expect(side).toContainText("Milestonev1Dec 10 · overdue");
  await expect(side.getByLabel("Sub-issues")).toContainText("pard#2Write the list docs");
  await expect(side.getByLabel("Sub-issues")).toContainText("Not in the chosen sources");
  // Text people read is never in text/muted (below AA): the key hint and the notes.
  const secondary = await tokenRgb(page, "--text-secondary");
  await expect(side.getByText("Not in the chosen sources")).toHaveCSS("color", secondary);
  const hints = page.locator(".hint-bar");
  await expect(hints).toHaveCSS("color", secondary);
  await expect(hints.locator(".hint")).toHaveText(["E edit", "JK next, previous", "R comment", "Esc back"]);
  await expect(side.getByLabel("Blocked by")).toContainText("pard#3Sync status bar");
  // Issue numbers are ids in the UI font: monospace is for code and git only.
  const family = (text: string) => d.getByText(text, { exact: true }).evaluate((el) => getComputedStyle(el).fontFamily);
  const ui = await d.evaluate((el) => getComputedStyle(el).fontFamily);
  expect(await family("kuxyy/pard#1")).toBe(ui);
  expect(await family("pard#3")).toBe(ui);
  await expect(side).toContainText("UpdatedDec 8, 2026");
  // The fields sit in titled sections on the page, not in a panel of their own.
  // The issue's own planning is in Properties: no section for a GitHub Project.
  await expect(side.getByRole("heading", { level: 2 })).toHaveText(["Properties", "Sub-issues", "Blocked by"]);
  await expect(side.getByLabel("Properties")).toContainText("StatusIn progress");
  await snap(page, "test-results/issue-detail.png");
  await d.locator(".detail-main").evaluate((el) => (el.scrollTop = el.scrollHeight));
  await snap(page, "test-results/issue-detail-bottom.png");
});

test("safe raw HTML renders: <details> opens by its <summary>, with the pointer or the keyboard", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await openFirstIssue(page);
  const body = detailOf(page, "kuxyy/pard#1").getByLabel("Description");
  const block = body.locator("details");
  const summary = block.locator("summary");
  const hidden = block.getByText("Hidden details inside.");

  await expect(summary).toHaveText("Sync log");
  await expect(block).not.toHaveAttribute("open");
  await expect(hidden).toBeHidden();
  await expect(body.locator("kbd")).toHaveText("Esc");

  await summary.click();
  await expect(block).toHaveAttribute("open");
  await expect(hidden).toBeVisible();
  await expect(block.locator("strong")).toHaveText("details");
  await snap(page, "test-results/issue-detail-html.png");

  await page.keyboard.press("Enter"); // the summary keeps the focus
  await expect(hidden).toBeHidden();
});

test("unsafe raw HTML is stripped and never runs", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await openFirstIssue(page);
  const d = detailOf(page, "kuxyy/pard#1");
  const body = d.getByLabel("Description");
  const ranHtml = () => page.evaluate(() => (window as { __ranHtml?: boolean }).__ranHtml);

  // The elements GitHub allows stay, without their handlers and script URLs.
  await expect(body.locator("img")).toHaveCount(1);
  await expect(body.locator("img")).not.toHaveAttribute("onerror");
  const bad = body.locator("a", { hasText: "bad link" });
  await expect(bad).not.toHaveAttribute("onclick");
  expect((await bad.getAttribute("href")) ?? "").not.toContain("javascript:");
  await expect(body.locator("script, style")).toHaveCount(0);
  await bad.click();
  expect(await ranHtml()).toBeUndefined();
  // The <style> did not apply, and the link did not navigate.
  await expect(d).toBeVisible();
  expect(new URL(page.url()).pathname).toBe("/");
});

test("Esc goes back to the list with the focused row and the scroll it had", async ({ page }) => {
  await withSnapshot(page, manySnapshot(120));
  await page.goto("/");
  await expect(selected(page)).toBeVisible();
  for (let n = 0; n < 25; n++) await page.keyboard.press("j");
  const key = await selected(page).getAttribute("data-key");
  const scroll = await issues(page).evaluate((el) => el.scrollTop);
  expect(scroll).toBeGreaterThan(0);

  await page.keyboard.press("Enter");
  await expect(detailOf(page, key ?? "")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(detail(page)).toHaveCount(0);
  await expect(issues(page)).toBeFocused();
  await expect(selected(page)).toHaveAttribute("data-key", key ?? "");
  expect(await issues(page).evaluate((el) => el.scrollTop)).toBe(scroll);
  await expect(selected(page)).toBeInViewport({ ratio: 1 });
  await page.keyboard.press("j"); // the list has the keys again
  await expect(selected(page)).not.toHaveAttribute("data-key", key ?? "");
});

test("J/K in the detail walk the list order, and Esc lands on the last issue seen", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
  await page.keyboard.press("Enter");
  await expect(detailOf(page, "kuxyy/pard#2")).toBeVisible();
  await page.keyboard.press("j");
  await expect(detailOf(page, "kuxyy/pard#3")).toBeVisible();
  await page.keyboard.press("J"); // across the In progress header
  await expect(detailOf(page, "kuxyy/pard#1")).toBeVisible();
  await page.keyboard.press("k");
  await expect(detailOf(page, "kuxyy/pard#3")).toBeVisible();
  // Arrows scroll the description instead.
  await page.keyboard.press("ArrowDown");
  await expect(detailOf(page, "kuxyy/pard#3")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#3");
});

test("a sub-issue in the store opens by keyboard from the side panel", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await openFirstIssue(page);
  const link = page.getByRole("button", { name: "kuxyy/pard#2 Write the list docs" });
  await link.focus();
  await page.keyboard.press("Enter");
  await expect(detailOf(page, "kuxyy/pard#2")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
});

test("G I goes to the issue list and G S to the sources; a G waits about a second for its letter", async ({ page }) => {
  await page.clock.install();
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await openFirstIssue(page);

  await page.keyboard.press("g");
  await page.keyboard.press("i");
  await expect(detail(page)).toHaveCount(0);
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#1");

  await page.keyboard.press("g");
  await page.keyboard.press("s");
  await expect(page.getByRole("heading", { name: "Sources" })).toBeVisible();
  await expect(page.getByRole("listbox", { name: "Status" })).toHaveCount(0);
  await page.keyboard.press("G");
  await page.keyboard.press("I");
  await expect(issues(page)).toBeVisible();

  // A G left waiting longer than the timeout does nothing with the next letter.
  await page.keyboard.press("Enter");
  await expect(detail(page)).toHaveCount(1);
  await page.keyboard.press("g");
  await page.clock.fastForward(1200);
  await page.keyboard.press("i");
  await expect(detail(page)).toHaveCount(1);

  // While typing, G and S are just letters.
  await page.keyboard.press("Escape");
  await page.keyboard.press("/");
  await page.keyboard.type("gs");
  await expect(page.getByRole("searchbox", { name: "Filter by title" })).toHaveValue("gs");
  await expect(issues(page)).toBeVisible();
});

test("an open issue removed by a changed event goes back to the list", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await openFirstIssue(page);
  await answer(page, "fetch", EMPTY_SNAPSHOT);
  await emit(page, "changed", { entity: "Issues", ids: ["I_1"] });
  await expect(detail(page)).toHaveCount(0);
  await expect(issues(page)).toBeVisible();
  await expect(issues(page).locator('[data-key="kuxyy/pard#1"]')).toHaveCount(0);
  // It stays closed when the issue comes back.
  await answer(page, "fetch", { issues: [SMALL.issues[0]], project_items: [], projects: [] });
  await emit(page, "changed", { entity: "Issues", ids: ["I_1"] });
  await expect(issues(page).locator('[data-key="kuxyy/pard#1"]')).toHaveCount(1);
  await expect(detail(page)).toHaveCount(0);

  // A change to the open issue keeps the detail open and shows the new value. The list's focus
  // came back to #1 with it; K moves to #3, above it.
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await page.keyboard.press("k");
  await page.keyboard.press("Enter");
  await expect(detailOf(page, "kuxyy/pard#3")).toBeVisible();
  await answer(page, "fetch", { issues: [{ ...SMALL.issues[2], title: "Sync status bar, again" }], project_items: [], projects: [] });
  await emit(page, "changed", { entity: "Issues", ids: ["I_3"] });
  await expect(detailOf(page, "kuxyy/pard#3").getByRole("heading", { level: 1 })).toHaveText("Sync status bar, again");
});

test("the detail of an issue with nothing planned or described says so", async ({ page }) => {
  await withSnapshot(page, { ...EMPTY_SNAPSHOT, issues: [issueView(5, "Untriaged")], planning: [PARD_PLANNING] });
  await page.goto("/");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#5");
  await page.keyboard.press("Enter");
  const d = detailOf(page, "kuxyy/pard#5");
  await expect(d.getByLabel("Description")).toHaveText("No description.");
  const side = d.getByRole("complementary", { name: "Fields" });
  // Four planning rows in their order, each an empty button saying None.
  for (const field of ["Status", "Priority", "Estimate", "Milestone"]) {
    await expect(side.locator(`[data-edit="${field}"]`)).toHaveText("None");
  }
  await expect(side).toContainText("LabelsNone");
  await expect(side).toContainText("AssigneesUnassigned");
  await expect(side.getByRole("heading", { level: 2 })).toHaveText(["Properties"]);
});

/** An issue of a repository with its own statuses and priorities, and milestone. */
const OTHER = {
  ...EMPTY_SNAPSHOT,
  issues: [
    {
      ...plannedView(7, "Elsewhere issue", { status: ["Revisão", "Started"], priority: "P1", effort: "S", milestone: [1, "Release"] }),
      node_id: "I_other_7",
      repo: "acme/elsewhere",
      body: "Created by an agent in **another** repository.",
      labels: [{ name: "infra", color: "5319e7" }],
      assignees: [{ login: "octocat", avatar_url: "" }],
    },
  ],
  planning: [
    planningView("acme/elsewhere", {
      statuses: [["Revisão", "Started"], ["Feito", "Completed"]],
      priority: ["P0", "P1"],
      effort: ["S", "L"],
    }),
  ],
  milestones: [milestoneView("acme/elsewhere", 1, "Release", "2999-01-01")],
};

test("an issue of another chosen repository shows its own options' values with the markers of their category and name", async ({ page }) => {
  await withSnapshot(page, OTHER, ["kuxyy/pard", "acme/elsewhere"]);
  await page.goto("/");
  await issues(page).focus();
  await expect(selected(page)).toHaveAttribute("data-key", "acme/elsewhere#7");
  await page.keyboard.press("Enter");
  const d = detailOf(page, "acme/elsewhere#7");
  await expect(d.locator(".detail-meta .state-badge")).toHaveText("Open");
  await expect(d.getByLabel("Description").locator("strong")).toHaveText("another");
  const properties = d.getByRole("complementary", { name: "Fields" }).getByLabel("Properties");
  await expect(properties).toContainText("StatusRevisão");
  await expect(properties).toContainText("PriorityP1");
  await expect(properties).toContainText("EstimateS");
  await expect(properties).toContainText("MilestoneReleaseJan 1, 2999");
  await expect(properties).toContainText("AssigneesOoctocat");
  await expect(properties).toContainText("Labelsinfra");
  await expect(properties.locator(".status-icon")).toHaveClass(/in-progress/);
  await expect(properties.locator(".priority-icon")).toHaveClass(/high/);
  await snap(page, "test-results/issue-detail-mapped.png");
});

test("the detail names the owner whose Priority field is off, once, with the settings link and Ctrl+R", async ({ page }) => {
  // acme is an organisation (not the signed-in account); its repository has no Priority field.
  await withSnapshot(
    page,
    { ...OTHER, planning: [planningView("acme/elsewhere", { statuses: [["Revisão", "Started"]], priority: null })] },
    ["acme/elsewhere"],
  );
  await page.goto("/");
  await issues(page).focus();
  await page.keyboard.press("Enter");
  const d = detailOf(page, "acme/elsewhere#7");
  const link = d.getByRole("button", { name: "Turn on Priority for acme on GitHub" });
  await expect(link).toBeVisible();
  await expect(d.getByText("then press Ctrl+R")).toBeVisible();
  await link.click();
  expect((await calls(page, "open_on_github")).map((c) => c.args)).toEqual([
    { url: "https://github.com/organizations/acme/settings/issue-fields" },
  ]);
  // The field arrives with the next read: the line goes, with nothing to dismiss.
  await answer(page, "fetch", {
    ...EMPTY_SNAPSHOT,
    planning: [planningView("acme/elsewhere", { statuses: [["Revisão", "Started"]], priority: ["P0", "P1"] })],
  });
  await emit(page, "changed", { entity: "Planning", ids: ["acme/elsewhere"] });
  await expect(link).toHaveCount(0);
});

test("for the signed-in account's own repository the hint opens the personal settings page", async ({ page }) => {
  await withSnapshot(
    page,
    { ...SMALL, planning: [planningView("kuxyy/pard", { priority: null })] },
  );
  await page.goto("/");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
  await page.keyboard.press("Enter");
  const link = page.getByRole("button", { name: "Turn on Priority for kuxyy on GitHub" });
  await link.click();
  expect((await calls(page, "open_on_github")).map((c) => c.args)).toEqual([
    { url: "https://github.com/settings/issue-fields" },
  ]);
  // The P menu says the same, in its own line.
  await page.keyboard.press("p");
  await expect(page.locator(".field-menu").getByRole("button", { name: "Turn on Priority for kuxyy on GitHub" })).toBeVisible();
});

const COMMENTED = {
  ...SMALL,
  comments: [
    // Out of order, as a patch may leave them: shown oldest first.
    { ...commentView(2, 1, AGENT_COMMENT, 90), author_login: "kuxyy", author_avatar_url: "" },
    commentView(
      1,
      1,
      'Reproduced on Windows. <img src="x" onerror="window.__ranHtml = true"><script>window.__ranHtml = true</script><style>body { display: none }</style>',
      30,
    ),
    commentView(3, 2, "On another issue", 10),
  ],
};

test("the detail shows the issue's comments below the description, oldest first", async ({ page }) => {
  await withSnapshot(page, COMMENTED);
  await page.goto("/");
  await openFirstIssue(page);
  const section = detailOf(page, "kuxyy/pard#1").getByRole("region", { name: "Comments" });
  await expect(section.getByRole("heading", { level: 2 })).toHaveText("Comments 2");
  const comments = section.getByRole("listitem").filter({ has: page.locator(".comment-head") });
  await expect(comments).toHaveCount(2);
  await expect(comments.nth(0)).toHaveAttribute("aria-label", "Comment by octocat");
  await expect(comments.nth(0)).toContainText("Reproduced on Windows.");
  await expect(comments.nth(0).locator("time")).toHaveText("Dec 9, 2026");
  await expect(comments.nth(0).locator("img.avatar")).toHaveJSProperty("width", 18);
  // The second, by an account without a picture: its initial, and the body as Markdown.
  await expect(comments.nth(1).locator(".comment-head")).toContainText("kuxyy");
  await expect(comments.nth(1).locator(".avatar-initial")).toHaveText("K");
  await expect(comments.nth(1).locator("strong")).toHaveText("simulated day");
  await expect(comments.nth(1).locator("li")).toHaveCount(2);
  await expect(comments.nth(1).locator("pre code")).toContainText("cargo test");
  // GitHub's safe subset: the image's handler is gone.
  await expect(comments.nth(0).locator("img:not(.avatar)")).not.toHaveAttribute("onerror");
  await expect(comments.nth(0).locator("script, style")).toHaveCount(0);
  expect(await page.evaluate(() => (window as { __ranHtml?: boolean }).__ranHtml)).toBeUndefined();
  // Colors only from tokens: the comment is a card, raised over the content panel.
  expect(await comments.nth(0).evaluate((el) => getComputedStyle(el).backgroundColor)).toBe(await tokenRgb(page, "--bg-elevated"));
  await section.scrollIntoViewIfNeeded();
  await snap(page, "test-results/issue-detail-comments.png");

  // An issue with no comments shows no heading and no list: only the comment box.
  await page.keyboard.press("Escape");
  await page.keyboard.press("j");
  await page.keyboard.press("Enter");
  await expect(detailOf(page, "kuxyy/pard#4")).toBeVisible();
  const none = detailOf(page, "kuxyy/pard#4").getByRole("region", { name: "Comments" });
  await expect(none.getByRole("heading")).toHaveCount(0);
  await expect(none.locator(".comment")).toHaveCount(0);
  await expect(none.getByRole("textbox", { name: "Comment" })).toBeVisible();
});

test("a comment edited or written on GitHub shows up in the open detail", async ({ page }) => {
  await withSnapshot(page, COMMENTED);
  await page.goto("/");
  await openFirstIssue(page);
  const section = detailOf(page, "kuxyy/pard#1").getByRole("region", { name: "Comments" });
  await answer(page, "fetch", {
    ...EMPTY_SNAPSHOT,
    comments: [commentView(1, 1, "Edited: fixed by the Budget", 30), commentView(4, 1, "A new one", 120)],
  });
  await emit(page, "changed", { entity: "Comments", ids: ["IC_1", "IC_4"] });
  await expect(section.getByRole("heading", { level: 2 })).toHaveText("Comments 3");
  const comments = section.getByRole("listitem").filter({ has: page.locator(".comment-head") });
  await expect(comments.nth(0)).toContainText("Edited: fixed by the Budget");
  await expect(comments.nth(2)).toContainText("A new one");
  expect((await calls(page, "fetch")).at(-1)?.args).toEqual({ entity: "Comments", ids: ["IC_1", "IC_4"] });
});
