import { expect, test, type Locator, type Page } from "@playwright/test";
import {
  AVATAR,
  calls,
  EMPTY_SNAPSHOT,
  issueView,
  milestoneView,
  mockIpc,
  openAllIssues,
  pardProjectView,
  PARD_PLANNING,
  plannedView,
  planningView,
  snap,
  tokenRgb,
} from "./tauri-mock.ts";
import { expectOptions, pickOption, issueFilter, viewButton } from "./select.ts";

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

/** Signed in with kuxyy/pard (and the repositories given), with `snapshot` answering `snapshot`. */
function withSnapshot(page: Page, snapshot: unknown, repos: string[] = ["kuxyy/pard"]) {
  return mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos },
    available_sources: { repos: [] },
    set_sources: null,
    sign_out: null,
    snapshot,
    fetch: EMPTY_SNAPSHOT,
  });
}

const SMALL = {
  ...EMPTY_SNAPSHOT,
  issues: [
    plannedView(1, "Fix the sync loop", { status: ["In progress", "Started"], priority: "P0", milestone: [1, "v1"] }, { labels: [{ name: "bug", color: "d73a4a" }], updated_at: "2026-12-08T12:00:00Z" }),
    plannedView(2, "Write the list docs", { status: ["Todo", "Planned"], priority: "P2", milestone: [2, "v2"] }, { labels: [{ name: "docs", color: "0075ca" }], updated_at: "2026-12-07T00:00:00Z" }),
    plannedView(3, "Sync status bar", { status: ["Todo", "Planned"], priority: "P1" }, { updated_at: "2026-12-06T00:00:00Z" }),
    { ...issueView(4, "Old idea"), state: "Closed" },
    issueView(5, "Untriaged"),
    plannedView(6, "Shipped thing", { status: ["Done", "Completed"] }, { updated_at: "2026-12-05T00:00:00Z" }),
  ],
  planning: [PARD_PLANNING],
  milestones: [milestoneView("kuxyy/pard", 1, "v1", "2026-12-10"), milestoneView("kuxyy/pard", 2, "v2", "2999-01-01")],
};

const issues = (page: Page) => page.getByRole("listbox", { name: "Issues" });
const selected = (page: Page) => issues(page).locator('[role="option"][aria-selected="true"]');
const rowTexts = (page: Page) =>
  issues(page)
    .locator(".group-row, .issue-row")
    .evaluateAll((rows) => rows.map((r) => (r.classList.contains("group-row") ? `[${r.textContent}]` : r.getAttribute("data-key"))));

test("the list groups issues by status, in order, with counts and hides empty groups", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await expect(issues(page)).toBeVisible();
  await expect.poll(() => rowTexts(page)).toEqual([
    "[Todo2]",
    "kuxyy/pard#2",
    "kuxyy/pard#3",
    "[In progress1]",
    "kuxyy/pard#1",
    "[Done1]",
    "kuxyy/pard#6",
    "[No status1]",
    "kuxyy/pard#5",
    "[Closed1]",
    "kuxyy/pard#4",
  ]);
  const row = issues(page).getByRole("option", { name: "kuxyy/pard#1 Fix the sync loop" });
  await expect(row).toContainText("pard#1");
  await expect(row).toContainText("Dec 8");
  await expect(row.getByLabel("P0")).toBeVisible();
  // Measurements from docs/design.md: 44 px rows, 36 px group headers.
  expect((await row.boundingBox())?.height).toBe(44);
  expect((await issues(page).locator(".group-row").first().boundingBox())?.height).toBe(36);
  await snap(page, "test-results/issue-list.png");
});

test("a key pressed as soon as the rows show reaches the list", async ({ page }) => {
  await withSnapshot(page, SMALL);
  // J in the same task that first shows a selected row, before the browser paints: a listener
  // added after paint (a passive effect) is still the one of the empty list, and J is lost.
  // On CI this showed up as a key lost now and then between an expect and the next press.
  await page.addInitScript(() => {
    const observer = new MutationObserver(() => {
      if (!document.querySelector('[role="listbox"] [role="option"][aria-selected="true"]')) return;
      observer.disconnect();
      document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "j", bubbles: true }));
    });
    observer.observe(document, { childList: true, subtree: true, attributes: true });
  });
  await page.goto("/");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#3");
});

test("J/K and the arrows move the focus across groups, skipping headers", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
  await expect(issues(page)).toBeFocused();

  await page.keyboard.press("j");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#3");
  await page.keyboard.press("J"); // across the In progress header
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#1");
  await page.keyboard.press("ArrowDown");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#6");
  await page.keyboard.press("k");
  await page.keyboard.press("ArrowUp");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#3");
  await expect(selected(page)).toHaveCount(1);
  await expect(issues(page)).toHaveAttribute("aria-activedescendant", (await selected(page).getAttribute("id")) ?? "");
});

test("rapid J/K presses in the same tick move one issue per press", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#2");

  // Dispatch two keydowns synchronously before React re-renders and re-binds the effect.
  await page.evaluate(() => {
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "j", cancelable: true }));
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "j", cancelable: true }));
  });
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#1");

  await page.evaluate(() => {
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "k", cancelable: true }));
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "k", cancelable: true }));
  });
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
});

test("/ focuses the text filter, letters type there, and Esc clears it, then leaves it", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  const filter = page.getByRole("searchbox", { name: "Filter by title" });
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
  // The key is in the footer's hint bar, not typed into the placeholder nor drawn in the field.
  await expect(filter).toHaveAttribute("placeholder", "Filter by title");
  await expect(page.locator(".hint-bar .hint")).toHaveText(["/ search"]);
  await expect(page.locator(".filters kbd")).toHaveCount(0);

  await page.keyboard.press("/");
  await expect(filter).toBeFocused();
  await page.keyboard.type("SYNC jk");
  await expect(filter).toHaveValue("SYNC jk");
  await expect(selected(page)).toHaveCount(0); // nothing matches "sync jk"
  await expect(issues(page)).toContainText("No issues match the filters.");
  await page.keyboard.press("Backspace");
  await page.keyboard.press("Backspace");
  await page.keyboard.press("Backspace");
  await expect.poll(() => rowTexts(page)).toEqual(["[Todo1]", "kuxyy/pard#3", "[In progress1]", "kuxyy/pard#1"]);
  await expect(page.getByText("2 of 6")).toBeVisible();
  await snap(page, "test-results/issue-list-filtered.png");

  await page.keyboard.press("Escape");
  await expect(filter).toHaveValue("");
  await expect(filter).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(issues(page)).toBeFocused();
  await page.keyboard.press("j");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#3");
});

test("the label and priority menus filter the list", async ({ page }) => {
  await withSnapshot(page, SMALL);
  await page.goto("/");
  await pickOption(await issueFilter(page, "Filter by label"), "bug");
  await expect.poll(() => rowTexts(page)).toEqual(["[In progress1]", "kuxyy/pard#1"]);
  await pickOption(await issueFilter(page, "Filter by label"), "Any label");
  const priority = await issueFilter(page, "Filter by priority");
  await pickOption(priority, "No priority");
  await expect.poll(() => rowTexts(page)).toEqual([
    "[Done1]",
    "kuxyy/pard#6",
    "[No status1]",
    "kuxyy/pard#5",
    "[Closed1]",
    "kuxyy/pard#4",
  ]);
  // A letter in a menu stays there; Esc gives the keys back to the list.
  await priority.focus();
  await page.keyboard.press("j");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#6");
  await page.keyboard.press("Escape");
  await page.keyboard.press("j");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#5");
});

test("the view menu's split row switches the priority icons between lines and bars and keeps the choice", async ({ page }) => {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    snapshot: SMALL,
    fetch: EMPTY_SNAPSHOT,
    priority_icons: "Bars",
  });
  await page.goto("/");
  const icon = issues(page).getByRole("option", { name: /pard#1 / }).locator(".priority-icon");
  // The saved choice is read on start.
  await expect(icon).toHaveAttribute("data-style", "Bars");
  await expect(icon).toHaveClass(/urgent/);

  // By keyboard: the view button opens its menu on the view; down past the four views lands on
  // the split row at the chosen style, left and right move between its halves, Enter picks.
  await viewButton(page).focus();
  await page.keyboard.press("Enter");
  const menu = page.getByRole("menu", { name: "View" });
  // It hangs from the button's right edge, so it grows from the middle of that 28 px button (`placeBox`).
  await expect(menu).toHaveCSS("transform-origin", "196px 0px");
  const row = menu.getByRole("group", { name: "Priority icons" });
  await expect(row.getByRole("menuitemradio", { name: "Bars" })).toHaveAttribute("aria-checked", "true");
  await expect(menu.getByRole("menuitemradio", { name: "List" })).toBeFocused();
  for (let n = 0; n < 4; n++) await page.keyboard.press("ArrowDown");
  await expect(row.getByRole("menuitemradio", { name: "Bars" })).toBeFocused();
  // The two halves sit side by side on one row.
  const lines = await row.getByRole("menuitemradio", { name: "Lines" }).boundingBox();
  const bars = await row.getByRole("menuitemradio", { name: "Bars" }).boundingBox();
  expect(lines && bars && Math.abs(lines.y - bars.y) < 1 && lines.x < bars.x).toBe(true);
  await snap(page, "test-results/display-menu.png");
  await page.keyboard.press("ArrowLeft");
  await expect(row.getByRole("menuitemradio", { name: "Lines" })).toBeFocused();
  // The list underneath does not move while the menu has the keys.
  const before = await selected(page).getAttribute("data-key");
  await page.keyboard.press("Enter");
  await expect(menu).toHaveCount(0);
  await expect(selected(page)).toHaveAttribute("data-key", before ?? "");
  await expect(icon).toHaveAttribute("data-style", "Lines");
  await expect(viewButton(page)).toBeFocused();
  await expect(viewButton(page)).toHaveAccessibleName("View: List");
  expect((await calls(page, "set_priority_icons")).map((c) => c.args)).toEqual([{ icons: "Lines" }]);
  await snap(page, "test-results/issue-list-lines.png");

  // Esc closes without a change; a click picks.
  await viewButton(page).click();
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);
  await viewButton(page).click();
  await row.getByRole("menuitemradio", { name: "Bars" }).click();
  await expect(icon).toHaveAttribute("data-style", "Bars");
  expect(await calls(page, "set_priority_icons")).toHaveLength(2);
  await snap(page, "test-results/issue-list-bars.png");
});

/**
 * Statuses deliberately not in the usual order, priorities whose names the app knows (P0 to P3)
 * and one it does not (Média, no marker), a milestone. Issue #9 is from acme/elsewhere, which
 * offers the same statuses and one more of its own.
 */
const MAPPED = {
  ...EMPTY_SNAPSHOT,
  issues: [
    plannedView(1, "Review the sync", { status: ["Review", "Started"], priority: "P0", milestone: [2, "v2"] }, {
      updated_at: "2026-12-08T00:00:00Z",
      assignees: [
        { login: "octocat", avatar_url: AVATAR },
        { login: "kuxyy", avatar_url: "" },
      ],
    }),
    plannedView(2, "Doing the list", { status: ["Doing", "Started"], priority: "P1", milestone: [1, "v1"] }, { updated_at: "2026-12-07T00:00:00Z" }),
    plannedView(3, "Backlog idea", { status: ["Backlog", "Backlog"], priority: "P3" }, { assignees: [{ login: "hubot", avatar_url: "" }] }),
    plannedView(4, "Shipped thing", { status: ["Shipped", "Completed"], priority: "Média", milestone: [1, "v1"] }),
    { ...plannedView(9, "From another repository", { status: ["Doing", "Started"], priority: "Média" }), node_id: "I_other_9", repo: "acme/elsewhere" },
  ],
  planning: [
    planningView("kuxyy/pard", {
      statuses: [["Review", "Started"], ["Doing", "Started"], ["Backlog", "Backlog"], ["Shipped", "Completed"]],
      priority: ["P0", "P1", "P2", "P3", "Média"],
    }),
    planningView("acme/elsewhere", {
      statuses: [["Doing", "Started"], ["Backlog", "Backlog"], ["Parked", "Other"]],
      priority: ["P0", "Média"],
    }),
  ],
  milestones: [
    milestoneView("kuxyy/pard", 1, "v1", "2999-01-01"),
    milestoneView("kuxyy/pard", 2, "v2", "2999-02-01"),
    milestoneView("acme/elsewhere", 1, "v1", "2999-01-01"),
  ],
};

test("the repositories' own options drive the list: status order, priority markers, the milestone filter and assignees", async ({
  page,
}) => {
  await withSnapshot(page, MAPPED, ["kuxyy/pard", "acme/elsewhere"]);
  await page.goto("/");
  await openAllIssues(page);
  // GitHub's own status order, the first repository's first; the other's new status comes after.
  await expect.poll(() => rowTexts(page)).toEqual([
    "[Review1]",
    "kuxyy/pard#1",
    "[Doing2]",
    "acme/elsewhere#9",
    "kuxyy/pard#2",
    "[Backlog1]",
    "kuxyy/pard#3",
    "[Shipped1]",
    "kuxyy/pard#4",
  ]);
  // The markers follow each status's category and each priority's name.
  const group = (name: string) => issues(page).locator(".group-row", { hasText: name }).locator(".status-icon");
  await expect(group("Review")).toHaveClass(/in-progress/);
  await expect(group("Shipped")).toHaveClass(/done/);
  const row = (key: string) => issues(page).locator(`[data-key="${key}"]`);
  await expect(row("kuxyy/pard#1").getByLabel("P0")).toBeVisible();
  await expect(row("kuxyy/pard#1").locator(".priority-icon")).toHaveClass(/urgent/);
  await expect(row("kuxyy/pard#2").locator(".priority-icon")).toHaveClass(/high/);
  await expect(row("kuxyy/pard#3").locator(".priority-icon")).toHaveClass(/low/);
  // A name the app does not know has no marker, and the row still says it.
  await expect(row("kuxyy/pard#4").getByLabel("Média")).toHaveCount(1);
  await expect(row("acme/elsewhere#9")).toContainText("elsewhere#9");
  // One number column: titles start on one line whatever the repository's name.
  const titleX = async (key: string) => (await row(key).locator(".issue-title").boundingBox())?.x;
  expect(await titleX("kuxyy/pard#1")).toBeCloseTo((await titleX("acme/elsewhere#9")) ?? 0, 0);
  // The listbox exposes only options: headers are hidden, each option says its group and place.
  await expect(issues(page).locator(".group-row").first()).toHaveAttribute("aria-hidden", "true");
  await expect(row("acme/elsewhere#9")).toHaveAttribute("aria-description", "Doing");
  await expect(row("acme/elsewhere#9")).toHaveAttribute("aria-posinset", "2");
  await expect(row("acme/elsewhere#9")).toHaveAttribute("aria-setsize", "5");

  // Assignees: avatars of `--size-avatar` before the date, the initial without a picture; the row stays 44 px.
  const avatars = row("kuxyy/pard#1").getByLabel("Assigned to octocat, kuxyy");
  await expect(avatars.locator("img.avatar")).toHaveAttribute("src", AVATAR);
  await expect(avatars.locator(".avatar-initial")).toHaveText("K");
  expect((await avatars.locator(".avatar").first().boundingBox())?.width).toBe(18);
  expect((await avatars.locator(".avatar").first().boundingBox())?.height).toBe(18);
  expect((await row("kuxyy/pard#1").boundingBox())?.height).toBe(44);
  await expect(row("kuxyy/pard#3").getByLabel("Assigned to hubot")).toHaveText("H");
  await expect(row("kuxyy/pard#2").locator(".row-assignees")).toHaveCount(0);
  await snap(page, "test-results/issue-list-mapped.png");

  // The milestone menu lists the repositories' milestones once each, dated first, and filters.
  const milestone = await issueFilter(page, "Filter by milestone");
  await expectOptions(milestone, ["Any milestone", "No milestone", "v1", "v2"]);
  await pickOption(milestone, "v1");
  await expect.poll(() => rowTexts(page)).toEqual(["[Doing1]", "kuxyy/pard#2", "[Shipped1]", "kuxyy/pard#4"]);
  await pickOption(milestone, "No milestone");
  await expect.poll(() => rowTexts(page)).toEqual(["[Doing1]", "acme/elsewhere#9", "[Backlog1]", "kuxyy/pard#3"]);
  // Esc closes the filter menu and gives the focus back to its button.
  await milestone.focus();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "Filter, 1 on" })).toBeFocused();
  await pickOption(await issueFilter(page, "Filter by milestone"), "Any milestone");
  await expect(page.getByText("5", { exact: true })).toBeVisible();
  // The priority menu offers the repositories' options in their own order.
  await expectOptions(await issueFilter(page, "Filter by priority"), [
    "Any priority",
    "No priority",
    "P0",
    "P1",
    "P3",
    "Média",
  ]);
  await pickOption(await issueFilter(page, "Filter by priority"), "P0");
  await expect.poll(() => rowTexts(page)).toEqual(["[Review1]", "kuxyy/pard#1"]);
});

/** A pull request of kuxyy/pard as `snapshot` returns it. */
function prView(number: number, extra: Record<string, unknown> = {}) {
  return {
    node_id: `PR_${number}`,
    repo: "kuxyy/pard",
    repo_id: "R_pard",
    number,
    title: `PR ${number}`,
    author: { login: "octo-agent[bot]", avatar_url: "", is_bot: true },
    labels: [],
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
    created_at: "2026-12-08T10:00:00Z",
    updated_at: "2026-12-08T11:00:00Z",
    merged_at: null,
    closed_at: null,
    body: "",
    write: null,
    ...extra,
  };
}

const COLUMNS = {
  ...EMPTY_SNAPSHOT,
  issues: [
    plannedView(1, "Bots: one owner for the staging push, without a shared worktree", { status: ["Todo", "Planned"], priority: "P1" }, {
      labels: [
        { name: "Hub", color: "8b949e" },
        { name: "Improvement", color: "3b82f6" },
        { name: "Bug", color: "not-a-color" },
        { name: "Docs", color: "0075ca" },
      ],
      assignees: [{ login: "octocat", avatar_url: AVATAR }],
      updated_at: "2026-12-09T12:00:00Z",
    }),
    plannedView(2, "Agents: one place for delivery status", { status: ["Todo", "Planned"] }, { updated_at: "2026-12-08T12:00:00Z" }),
    plannedView(3, "Hub: rebuild the screen when the build is stale", { status: ["In progress", "Started"], priority: "P0" }, { updated_at: "2026-12-07T12:00:00Z" }),
  ],
  planning: [PARD_PLANNING],
  pull_requests: [
    prView(31, { title: "Move the staging push to one owner", closing_issue_ids: ["I_1"] }),
    prView(33, { state: "merged", group: null, closing_issue_ids: ["I_1"], merged_at: "2026-12-09T00:00:00Z" }),
    prView(14, { is_draft: true, group: "Draft", closing_issue_ids: ["I_3"] }),
  ],
};

test("a row shows priority, key, status, title, labels, linked PR, assignee and date, in that order", async ({
  page,
}) => {
  await withSnapshot(page, COLUMNS);
  await page.goto("/");
  const row = issues(page).locator('[data-key="kuxyy/pard#1"]');
  await expect(row).toBeVisible();

  const columns = [
    ".priority-marker",
    ".issue-number",
    ".row-status",
    ".issue-title",
    ".pr-state-chip",
    ".row-label",
    ".row-assignees",
    ".issue-date",
  ];
  const lefts: number[] = [];
  for (const column of columns) {
    const box = await row.locator(column).first().boundingBox();
    expect(box, column).not.toBeNull();
    lefts.push(box?.x ?? 0);
  }
  expect(lefts).toEqual([...lefts].sort((a, b) => a - b));
  // The date ends the row, at its right edge.
  const rowBox = await row.boundingBox();
  const dateBox = await row.locator(".issue-date").boundingBox();
  expect((rowBox?.x ?? 0) + (rowBox?.width ?? 0) - ((dateBox?.x ?? 0) + (dateBox?.width ?? 0))).toBeLessThanOrEqual(13);

  // Every row has its status icon, in its group's tone.
  await expect(row.locator(".row-status .status-icon")).toHaveClass(/todo/);
  await expect(issues(page).locator('[data-key="kuxyy/pard#3"] .row-status .status-icon')).toHaveClass(/in-progress/);
  // Three label pills, the rest counted; a color that is not a hex code falls back to a token.
  await expect(row.locator(".row-label")).toHaveText(["Hub", "Improvement", "Bug"]);
  await expect(row.locator(".row-label-more")).toHaveText("+1");
  await expect(row.locator(".row-label .label-dot").nth(2)).toHaveAttribute("style", /var\(--text-muted\)/);
  // An open PR shows its state in a chip, which replaces the number badge; the merged one is not counted.
  await expect(row.locator(".pr-state-chip")).toHaveText("Needs review");
  await expect(row.locator(".row-pr")).toHaveCount(0);
  await expect(issues(page).locator('[data-key="kuxyy/pard#3"] .pr-state-chip')).toHaveAttribute("data-icon", "draft");
  await expect(issues(page).locator('[data-key="kuxyy/pard#2"] .pr-state-chip')).toHaveCount(0);
  await expect(row).toContainText("Dec 9");
  expect((await row.boundingBox())?.height).toBe(44);
  await snap(page, "test-results/issue-list-columns.png");
});

/** The text of the pill painted at a point. */
const pillAt = (page: Page, x: number, y: number) =>
  page.evaluate(([x, y]) => document.elementFromPoint(x, y)?.closest(".row-pill")?.textContent, [x, y] as const);

const boxOf = async (locator: Locator) => {
  const box = await locator.boundingBox();
  if (box === null) throw new Error("not on screen");
  return box;
};

test("a merged linked PR is drawn in the purple token, a closed one in the danger token", async ({ page }) => {
  await withSnapshot(page, {
    ...COLUMNS,
    pull_requests: [
      prView(33, { state: "merged", group: null, closing_issue_ids: ["I_1"], merged_at: "2026-12-09T00:00:00Z" }),
      prView(34, { state: "closed", group: null, closing_issue_ids: ["I_3"], closed_at: "2026-12-09T00:00:00Z" }),
    ],
  });
  await page.goto("/");
  const icon = (number: number) => issues(page).locator(`[data-key="kuxyy/pard#${number}"] .row-pr .pr-state-icon`);
  const token = (name: string) =>
    page.evaluate((name) => {
      const probe = document.body.appendChild(document.createElement("span"));
      probe.style.color = `var(${name})`;
      const color = getComputedStyle(probe).color;
      probe.remove();
      return color;
    }, name);
  expect(await token("--pr-merged")).not.toBe(await token("--accent"));
  await expect(icon(1)).toHaveCSS("color", await token("--pr-merged"));
  await expect(icon(3)).toHaveCSS("color", await token("--danger"));
});

test("stacked labels spread over the title while hovered, without moving it, and close again", async ({ page }) => {
  await withSnapshot(page, COLUMNS);
  await page.goto("/");
  const row = issues(page).locator('[data-key="kuxyy/pard#1"]');
  const group = row.locator(".row-labels");
  const pills = group.locator(".row-label-stack .row-pill");
  const title = row.locator(".issue-title");
  await expect(pills).toHaveText(["Hub", "Improvement", "Bug", "+1"]);

  // At rest: each pill lies over the one before, a slice showing, and the group is as wide as they.
  const groupBox = await boxOf(group);
  const [first, second] = [await boxOf(pills.nth(0)), await boxOf(pills.nth(1))];
  expect(second.x - first.x).toBeLessThanOrEqual(50 + 0.5);
  expect(second.x).toBeLessThan(first.x + first.width);
  expect(first.x).toBeGreaterThanOrEqual(groupBox.x - 0.5);
  const more = await boxOf(pills.nth(3));
  expect(more.x + more.width).toBeCloseTo(groupBox.x + groupBox.width, 0);
  // The later pill is the one painted where they overlap.
  expect(await pillAt(page, second.x + 2, second.y + second.height / 2)).toBe("Improvement");
  const titleAtRest = await boxOf(title);
  await snap(page, "test-results/issue-list-labels-stacked.png");

  await group.hover();
  // Spread: apart, whole, and right-anchored over the end of the title, which stays where it was.
  await expect.poll(async () => (await boxOf(pills.nth(1))).x - (await boxOf(pills.nth(0))).x - (await boxOf(pills.nth(0))).width).toBeCloseTo(4, 0);
  await expect
    .poll(() => pills.nth(1).locator(".pill-text").evaluate((e) => e.scrollWidth - e.clientWidth))
    .toBe(0);
  const spreadMore = await boxOf(pills.nth(3));
  expect(spreadMore.x + spreadMore.width).toBeCloseTo(groupBox.x + groupBox.width, 0);
  const spreadFirst = await boxOf(pills.nth(0));
  expect(spreadFirst.x).toBeLessThan(groupBox.x - 40);
  // Its soft edge, 16 px wide, shows left of it, over whatever of the title it reaches.
  await expect
    .poll(() => group.locator(".row-label-stack").evaluate((e) => getComputedStyle(e, "::before").opacity))
    .toBe("1");
  expect(await boxOf(title)).toEqual(titleAtRest);
  // Nothing clips the pill that left the group's own room.
  expect(await pillAt(page, spreadFirst.x + spreadFirst.width / 2, spreadFirst.y + spreadFirst.height / 2)).toBe("Hub");
  await snap(page, "test-results/issue-list-labels-spread.png");

  await page.mouse.move(0, 0);
  await expect.poll(async () => (await boxOf(pills.nth(0))).x).toBeCloseTo(first.x, 0);
  expect(await boxOf(title)).toEqual(titleAtRest);
});

test("only the labels themselves spread them: not the title, not the rest of the row", async ({ page }) => {
  // No motion: what a hover changes is there at once, so "nothing changed" means it.
  await page.emulateMedia({ reducedMotion: "reduce" });
  await withSnapshot(page, COLUMNS);
  await page.goto("/");
  const row = issues(page).locator('[data-key="kuxyy/pard#1"]');
  const firstPill = row.locator(".row-label-stack .row-pill").first();
  const rest = (await boxOf(firstPill)).x;
  // The stack's own box is as wide as the spread, but the stretch of title it spans is not theirs.
  for (const part of [".issue-title", ".issue-date"]) {
    await row.locator(part).hover();
    expect((await boxOf(firstPill)).x, part).toBe(rest);
  }
  await row.locator(".row-labels").hover();
  expect((await boxOf(firstPill)).x).toBeLessThan(rest - 40);
});

test("a single pill keeps its natural width, unstacked", async ({ page }) => {
  const name = "waiting for the upstream release";
  await withSnapshot(page, {
    ...COLUMNS,
    issues: [{ ...issueView(1, "One label"), labels: [{ name, color: "0075ca" }] }],
    pull_requests: [],
  });
  await page.goto("/");
  const pill = issues(page).locator(".row-label");
  await expect(pill).toHaveText(name);
  await expect(issues(page).locator(".row-labels.stacked")).toHaveCount(0);
  expect((await boxOf(pill)).width).toBeGreaterThan(150);
  expect((await boxOf(pill)).height).toBe(24);
});

test("a group header folds its issues away and back, and the keys skip the folded ones", async ({ page }) => {
  await withSnapshot(page, COLUMNS);
  await page.goto("/");
  await expect.poll(() => rowTexts(page)).toEqual([
    "[Todo2]",
    "kuxyy/pard#1",
    "kuxyy/pard#2",
    "[In progress1]",
    "kuxyy/pard#3",
  ]);
  const header = (name: string) => issues(page).locator(".group-row", { hasText: name });
  await expect(header("Todo").locator(".group-toggle")).toHaveAttribute("aria-expanded", "true");

  await header("Todo").locator(".group-toggle").click();
  await expect.poll(() => rowTexts(page)).toEqual(["[Todo2]", "[In progress1]", "kuxyy/pard#3"]);
  await expect(header("Todo").locator(".group-toggle")).toHaveAttribute("aria-expanded", "false");
  // The list keeps the keys, and the focus moves to an issue still shown.
  await expect(issues(page)).toBeFocused();
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#3");
  await page.keyboard.press("k");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#3");
  await snap(page, "test-results/issue-list-collapsed.png");

  await header("Todo").locator(".group-toggle").click();
  await expect.poll(() => rowTexts(page)).toEqual([
    "[Todo2]",
    "kuxyy/pard#1",
    "kuxyy/pard#2",
    "[In progress1]",
    "kuxyy/pard#3",
  ]);
  await page.keyboard.press("k");
  await expect(selected(page)).toHaveAttribute("data-key", "kuxyy/pard#2");
});

/** Two labels, a merged PR, two Projects; and a second issue with two merged PRs. */
const PROPERTIES = {
  ...EMPTY_SNAPSHOT,
  issues: [
    plannedView(1, "Agent hangs on the pending review", { status: ["In progress", "Started"] }, {
      labels: [
        { name: "Hub", color: "8b949e" },
        { name: "Bug", color: "d73a4a" },
      ],
      assignees: [{ login: "octocat", avatar_url: AVATAR }],
    }),
    plannedView(2, "Demands: description grows", { status: ["Todo", "Planned"] }, {}),
  ],
  planning: [PARD_PLANNING],
  pard_projects: [
    pardProjectView("pp_haven", "Haven", ["kuxyy/pard"]),
    pardProjectView("pp_all", "Everything", ["kuxyy/pard"]),
  ],
  pull_requests: [
    prView(68, { state: "merged", group: null, closing_issue_ids: ["I_1"], merged_at: "2026-12-09T00:00:00Z" }),
    prView(70, { state: "merged", group: null, closing_issue_ids: ["I_2"], merged_at: "2026-12-09T00:00:00Z" }),
    prView(71, { state: "merged", group: null, closing_issue_ids: ["I_2"], merged_at: "2026-12-09T00:00:00Z" }),
  ],
};

async function openProperties(page: Page, themeName = "Pard Dark") {
  await mockIpc(page, {
    app_info: APP_INFO,
    appearance: { theme: themeName, ui_font: null, mono_font: null, themes: [] },
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    available_sources: { repos: [] },
    snapshot: PROPERTIES,
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await openAllIssues(page);
  const row = issues(page).locator('[data-key="kuxyy/pard#1"]');
  await expect(row).toBeVisible();
  return row;
}

/** Hovers a row's pills and waits until they have finished spreading. */
async function spreadOut(row: Locator) {
  await row.locator(".row-labels").hover();
  // The cascade has run once the leftmost pill, which travels farthest, has no translation left.
  await expect(row.locator(".row-label-stack .row-pill").first()).toHaveCSS("transform", "none");
}

test("a stacked row shows the PR number whole, and counts several PRs", async ({ page }) => {
  const row = await openProperties(page);
  await expect(row.locator(".row-labels.stacked")).toHaveCount(1);
  await expect(row.locator(".row-label-stack .row-pr")).toHaveText("#68");
  const text = row.locator(".row-label-stack .row-pr .pill-text");
  expect(await text.evaluate((e) => e.scrollWidth - e.clientWidth)).toBe(0);
  await expect(issues(page).locator('[data-key="kuxyy/pard#2"] .row-label-stack .row-pr')).toHaveText("2 PRs");
});

test("a row stacks its labels, PR and Project, and an open Project is not repeated on its rows", async ({ page }) => {
  const row = await openProperties(page);
  await expect(row.locator(".row-label-stack .row-pill")).toHaveText(["Hub", "Bug", "#68", "2 Projects"]);
  await expect(row.locator(".row-label-stack .row-project svg")).toHaveCount(1);
  await expect(row.locator(".row-assignees")).toHaveCount(1);
  await page.locator(".sidebar").getByRole("group", { name: "Haven" }).getByRole("button", { name: "Issues" }).click();
  await expect(issues(page).locator('[data-key="kuxyy/pard#1"]')).toBeVisible();
  await expect(issues(page).locator(".row-label-stack .row-project")).toHaveCount(0);
});

test("every pill has a tooltip: the label, the PR with its title and state, the Project names", async ({ page }) => {
  const row = await openProperties(page);
  // Spread first, so the pills hold still under the pointer while it moves from one to the next.
  await spreadOut(row);
  const tip = (target: Locator, text: string) =>
    expect(async () => {
      await target.hover();
      await expect(page.getByRole("tooltip")).toHaveText(text, { timeout: 1500 });
    }).toPass();
  await tip(row.locator(".row-label-stack .row-label").first(), "Hub");
  await tip(row.locator(".row-label-stack .row-pr"), "#68 PR 68 (Merged)");
  await tip(row.locator(".row-label-stack .row-project"), "HavenEverything");
  const second = issues(page).locator('[data-key="kuxyy/pard#2"]');
  await spreadOut(second);
  await tip(second.locator(".row-label-stack .row-pr"), "#70 PR 70 (Merged)#71 PR 71 (Merged)");
});

test("the pills spread over a longer, differently eased transition than they close with", async ({ page }) => {
  const row = await openProperties(page);
  const pill = row.locator(".row-label-stack .row-pill").nth(1);
  // Transform and clip move together: the first of the two speaks for both.
  const style = (name: "transitionDuration" | "transitionTimingFunction") =>
    pill.evaluate((e, name) => getComputedStyle(e)[name].split(", ")[0], name);
  const token = (name: string) =>
    page.evaluate((name) => getComputedStyle(document.documentElement).getPropertyValue(name).trim(), name);
  const seconds = async (name: string) => `${parseFloat(await token(name)) / 1000}s`;
  const [slow, spread] = [await seconds("--speed-slow"), await seconds("--duration-spread-out")];
  expect(await style("transitionDuration")).toBe(slow);
  const closing = await style("transitionTimingFunction");
  await row.locator(".row-labels").hover();
  expect(await style("transitionDuration")).toBe(spread);
  expect(parseFloat(spread)).toBeGreaterThan(parseFloat(slow));
  expect(await style("transitionTimingFunction")).not.toBe(closing);
});

test("with reduced motion the pills spread and close at once: no transition on the pill, the stack or the meta", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  const row = await openProperties(page);
  const parts = [row.locator(".row-label-stack .row-pill").nth(1), row.locator(".row-label-stack"), row.locator(".row-meta")];
  const durations = () =>
    Promise.all(parts.map((part) => part.evaluate((e) => getComputedStyle(e).transitionDuration.split(", ").every((d) => parseFloat(d) === 0))));
  expect(await durations()).toEqual([true, true, true]);
  await row.locator(".row-labels").hover();
  // Spread already, with nothing animating: the open state is there on the first frame.
  await expect(row.locator(".row-label-stack .row-pill").nth(1)).toHaveCSS("transform", "none");
  expect(await durations()).toEqual([true, true, true]);
  expect(await row.evaluate((e) => e.getAnimations({ subtree: true }).length)).toBe(0);
});

test("a pill is a raised layer: the control shadow, each later one painted over the one before", async ({ page }) => {
  const row = await openProperties(page);
  const pills = row.locator(".row-label-stack .row-pill");
  const control = await page.evaluate(() => {
    const probe = document.body.appendChild(document.createElement("span"));
    probe.style.boxShadow = "var(--shadow-control)";
    const shadow = getComputedStyle(probe).boxShadow;
    probe.remove();
    return shadow;
  });
  expect(control).not.toBe("none");
  for (const index of [0, 1, 2, 3]) await expect(pills.nth(index)).toHaveCSS("box-shadow", control);
  const [hub, bug] = [await boxOf(pills.nth(0)), await boxOf(pills.nth(1))];
  expect(bug.x).toBeLessThan(hub.x + hub.width);
  expect(await pillAt(page, bug.x + 2, bug.y + bug.height / 2)).toBe("Bug");
});

/** Rows with the most a row draws: long label names, a PR (or two) and Projects. */
const CROWDED = {
  ...PROPERTIES,
  issues: [
    plannedView(1, "Agent hangs on the pending review while the staging push is stuck", { status: ["In progress", "Started"] }, {
      labels: [
        { name: "Hub", color: "8b949e" },
        { name: "Improvement", color: "3b82f6" },
        { name: "waiting for the upstream release", color: "0075ca" },
        { name: "Docs", color: "d73a4a" },
        { name: "Extra", color: "d73a4a" },
      ],
      assignees: [{ login: "octocat", avatar_url: AVATAR }],
    }),
    plannedView(2, "Demands: description grows", { status: ["Todo", "Planned"] }, {
      labels: [
        { name: "Hub", color: "8b949e" },
        { name: "Bug", color: "d73a4a" },
      ],
    }),
  ],
};

async function openCrowded(page: Page) {
  await mockIpc(page, {
    app_info: APP_INFO,
    appearance: { theme: "Pard Dark", ui_font: null, mono_font: null, themes: [] },
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    available_sources: { repos: [] },
    snapshot: CROWDED,
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await openAllIssues(page);
  await expect(issues(page).locator(".row-label-stack").first()).toBeVisible();
}

for (const [name, viewport] of [
  ["wide", { width: 1440, height: 900 }],
  ["half-screen", { width: 950, height: 1042 }],
] as const) {
  test(`the stack never leaves its reserved width, and no pill is cut off by the date (${name})`, async ({ page }) => {
    await page.setViewportSize(viewport);
    await openCrowded(page);
    for (const key of ["kuxyy/pard#1", "kuxyy/pard#2"]) {
      const row = issues(page).locator(`[data-key="${key}"]`);
      for (const state of ["stacked", "spread"]) {
        if (state === "spread") await spreadOut(row);
        else await page.mouse.move(0, 0);
        const group = await boxOf(row.locator(".row-labels"));
        const date = await boxOf(row.locator(".issue-date"));
        const pills = row.locator(".row-label-stack .row-pill");
        for (let i = 0; i < (await pills.count()); i++) {
          const box = await boxOf(pills.nth(i));
          const where = `${key} ${state} pill ${i}`;
          // Right of every pill: inside the reserved width, which ends before the date column.
          expect(box.x + box.width, where).toBeLessThanOrEqual(group.x + group.width + 0.5);
          expect(box.x + box.width, where).toBeLessThanOrEqual(date.x);
        }
        const last = await boxOf(pills.last());
        expect(last.x + last.width).toBeCloseTo(group.x + group.width, 0);
        // The PR's and Project's words show whole, and the pill under the date's neighbour is the pill.
        for (const text of await row.locator(".row-label-stack .row-pr .pill-text, .row-label-stack .row-project .pill-text").all()) {
          expect(await text.evaluate((e) => e.scrollWidth - e.clientWidth), `${key} ${state} words`).toBe(0);
        }
        const pr = await boxOf(row.locator(".row-label-stack .row-pr"));
        expect(await pillAt(page, pr.x + pr.width - 14, pr.y + pr.height / 2), `${key} ${state} PR end`).toBe(
          await row.locator(".row-label-stack .row-pr").textContent(),
        );
      }
    }
    await page.mouse.move(0, 0);
    await snap(page, `test-results/pills-crowded-${name}.png`);
  });
}

test("stacked, a label wider than the PR over it is cut under the PR: nothing of it shows past the PR, toward the date", async ({ page }) => {
  await mockIpc(page, {
    app_info: APP_INFO,
    appearance: { theme: "Pard Dark", ui_font: null, mono_font: null, themes: [] },
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    available_sources: { repos: [] },
    snapshot: {
      ...EMPTY_SNAPSHOT,
      issues: [plannedView(1, "Probe repository pull requests", { status: ["Done", "Completed"] }, { labels: [{ name: "needs more information", color: "a2eeef" }] })],
      planning: [PARD_PLANNING],
      pull_requests: [prView(32, { state: "merged", group: null, closing_issue_ids: ["I_1"], merged_at: "2026-12-09T00:00:00Z" })],
    },
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await openAllIssues(page);
  const row = issues(page).locator('[data-key="kuxyy/pard#1"]');
  await expect(row.locator(".row-label-stack")).toBeVisible();
  await page.mouse.move(0, 0);
  const label = row.locator(".row-label-stack .row-label");
  const pr = await boxOf(row.locator(".row-label-stack .row-pr"));
  const date = await boxOf(row.locator(".issue-date"));
  // The label is the wider one, so stacked its natural box reaches past the PR.
  expect((await boxOf(label)).x + (await boxOf(label)).width).toBeGreaterThan(pr.x + pr.width);
  const y = pr.y + pr.height / 2;
  for (let x = pr.x + pr.width + 1; x < date.x; x += 2) expect(await pillAt(page, x, y), `x ${x}`).toBeFalsy();
  expect(await pillAt(page, pr.x + pr.width - 6, y)).toBe(await row.locator(".row-label-stack .row-pr").textContent());
  // Its slice shows left of the PR: the dot and its first letters.
  expect(await pillAt(page, pr.x - 20, y)).toBe("needs more information");
  // Spread, it shows whole.
  await spreadOut(row);
  const spread = await boxOf(label);
  expect(await pillAt(page, spread.x + spread.width - 6, spread.y + spread.height / 2)).toBe("needs more information");
});

for (const theme of ["Pard Dark", "Pard Light"]) {
  test(`a label's name is quieter than the PR and the Project, and lights up under the pointer (${theme})`, async ({ page }) => {
    const row = await openProperties(page, theme);
    const [muted, secondary, primary] = [
      await tokenRgb(page, "--text-muted"),
      await tokenRgb(page, "--text-secondary"),
      await tokenRgb(page, "--text-primary"),
    ];
    expect(muted).not.toBe(secondary);
    const label = row.locator(".row-label-stack .row-label").first();
    await expect(label).toHaveCSS("color", muted);
    await expect(label.locator(".pill-text")).toHaveCSS("opacity", "0.7");
    await expect(row.locator(".row-label-stack .row-pr")).toHaveCSS("color", secondary);
    await expect(row.locator(".row-label-stack .row-project")).toHaveCSS("color", secondary);
    await row.locator(".row-labels").hover();
    await label.hover();
    await expect(label).toHaveCSS("color", primary);
    await expect(label.locator(".pill-text")).toHaveCSS("opacity", "1");
  });
}

test("the pills spread as a cascade from the left and close as its mirror; reduced motion has none", async ({ page }) => {
  const row = await openProperties(page);
  const pills = row.locator(".row-label-stack .row-pill");
  const step = await page.evaluate(
    () => parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--delay-stagger-step")) / 1000,
  );
  expect(step).toBeGreaterThan(0);
  const delays = () =>
    pills.evaluateAll((all) => all.map((e) => parseFloat(getComputedStyle(e).transitionDelay)));
  const count = await pills.count();
  // Closing, at rest: the rightmost pill moves first, the leftmost last.
  await expect.poll(delays).toEqual(Array.from({ length: count }, (_, i) => +((count - 1 - i) * step).toFixed(6)));
  // Spreading: the leftmost pill moves first, each next one a step later.
  await row.locator(".row-labels").hover();
  await expect.poll(delays).toEqual(Array.from({ length: count }, (_, i) => +(i * step).toFixed(6)));

  await page.emulateMedia({ reducedMotion: "reduce" });
  expect(await pills.evaluateAll((all) => all.map((e) => getComputedStyle(e).transitionDuration))).toEqual(
    Array.from({ length: count }, () => "0s"),
  );
});

test("the pills move by transform and clip alone, and spreading lays nothing out", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", "layout counts come from the Chrome DevTools protocol");
  const row = await openProperties(page);
  const pills = row.locator(".row-label-stack .row-pill");
  const properties = () => pills.evaluateAll((all) => all.map((e) => getComputedStyle(e).transitionProperty));
  const count = await pills.count();
  const only = Array.from({ length: count }, () => "transform, clip-path");
  expect(await properties()).toEqual(only);
  await row.locator(".row-labels").hover();
  expect(await properties()).toEqual(only);
  await page.mouse.move(0, 0);

  const client = await page.context().newCDPSession(page);
  await client.send("Performance.enable");
  const layouts = async () => {
    const { metrics } = await client.send("Performance.getMetrics");
    return metrics.find((m) => m.name === "LayoutCount")?.value ?? 0;
  };
  // Spreading lasts the whole cascade (over half a second): a size or a margin on the move would
  // lay out on every one of its frames (a dozen and more in the window below); a transform lays
  // out nothing. The window ends before the tooltip's own delay, which lays out once.
  const frames = (count: number) =>
    page.evaluate(
      (count) =>
        new Promise<void>((resolve) => {
          const tick = (left: number) => (left === 0 ? resolve() : requestAnimationFrame(() => tick(left - 1)));
          tick(count);
        }),
      count,
    );
  await frames(30);
  await row.locator(".row-labels").hover();
  await frames(6);
  const before = await layouts();
  await frames(20);
  const during = (await layouts()) - before;
  await expect(pills.first()).not.toHaveCSS("transform", "none");
  expect(during).toBeLessThanOrEqual(2);
});

for (const [name, viewport] of [
  ["wide", { width: 1440, height: 900 }],
  ["half-screen", { width: 950, height: 1042 }],
] as const) {
  test(`row pills, stacked, mid-cascade and spread, in a ${name} window`, async ({ page }) => {
    await page.setViewportSize(viewport);
    await openCrowded(page);
    const row = issues(page).locator('[data-key="kuxyy/pard#1"]');
    const group = row.locator(".row-labels");
    const clip = async () => {
      const box = await boxOf(row);
      return { x: Math.max(0, box.x), y: box.y - 4, width: Math.min(box.width, viewport.width), height: box.height + 8 };
    };
    await page.mouse.move(0, 0);
    await page.screenshot({ path: `test-results/cascade-${name}-1-stacked.png`, clip: await clip() });
    await group.hover();
    // The leftmost pill is well on its way while the next ones follow: the chain is under way.
    const first = row.locator(".row-label-stack .row-pill").first();
    const stackedX = (await boxOf(first)).x;
    await expect.poll(async () => (await boxOf(first)).x).toBeLessThan(stackedX - 60);
    await expect(first).not.toHaveCSS("transform", "none");
    await page.screenshot({ path: `test-results/cascade-${name}-2-mid.png`, clip: await clip() });
    await expect(first).toHaveCSS("transform", "none");
    await page.screenshot({ path: `test-results/cascade-${name}-3-spread.png`, clip: await clip() });
  });
}

for (const [kind, themeName] of [["dark", "Pard Dark"], ["light", "Gruvbox Light"]] as const) {
  test(`row pills, stacked and spread, in the ${kind} theme`, async ({ page }) => {
    const row = await openProperties(page, themeName);
    await page.mouse.move(0, 0);
    await snap(page, `test-results/row-${kind}-stacked.png`);
    await spreadOut(row);
    await expect(row.locator(".row-label-stack .row-pr")).toBeVisible();
    await snap(page, `test-results/row-${kind}-spread.png`);
  });
}
