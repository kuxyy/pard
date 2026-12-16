import { expect, test, type Locator, type Page } from "@playwright/test";
import {
  AVATAR,
  calls,
  EMPTY_SNAPSHOT,
  issueView,
  itemView,
  mockIpc,
  openAllIssues,
  projectView,
  snap,
  ROADMAP,
} from "./tauri-mock.ts";
import { expectOptions, pickOption } from "./select.ts";

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

/** The chosen Projects as `sources` answers them: ids with the titles they were chosen with. */
const chosen = (ids: string[]) => ids.map((id) => ({ id, title: id === "PVT_roadmap" ? "Roadmap" : "" }));

/** Signed in with kuxyy/pard and the Projects given, with `snapshot` answering `snapshot`. */
function withSnapshot(page: Page, snapshot: unknown, projects: string[] = ["PVT_roadmap"]) {
  return mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"], projects: chosen(projects) },
    available_sources: { repos: [], projects: [] },
    set_sources: null,
    sign_out: null,
    snapshot,
    fetch: EMPTY_SNAPSHOT,
  });
}

const SMALL = {
  issues: [
    { ...issueView(1, "Fix the sync loop"), labels: [{ name: "bug", color: "d73a4a" }], updated_at: "2026-12-08T12:00:00Z" },
    { ...issueView(2, "Write the list docs"), labels: [{ name: "docs", color: "0075ca" }], updated_at: "2026-12-07T00:00:00Z" },
    { ...issueView(3, "Sync status bar"), updated_at: "2026-12-06T00:00:00Z" },
    { ...issueView(4, "Old idea"), state: "Closed" },
    issueView(5, "Untriaged"),
    { ...issueView(6, "Shipped thing"), updated_at: "2026-12-05T00:00:00Z" },
  ],
  project_items: [
    itemView(1, "PVT_roadmap", { Status: "In progress", Priority: "P0" }),
    // In two Projects: the first chosen one wins.
    itemView(2, "PVT_other", { Status: "Done" }),
    itemView(2, "PVT_roadmap", { Status: "Todo", Priority: "P2" }),
    itemView(3, "PVT_roadmap", { Status: "Todo", Priority: "P1" }),
    itemView(6, "PVT_roadmap", { Status: "Done" }),
  ],
  projects: [ROADMAP],
};

const issues = (page: Page) => page.getByRole("listbox", { name: "Issues" });
const selected = (page: Page) => issues(page).locator('[role="option"][aria-selected="true"]');
const rowTexts = (page: Page) =>
  issues(page)
    .locator(".group-row, .issue-row")
    .evaluateAll((rows) => rows.map((r) => (r.classList.contains("group-row") ? `[${r.textContent}]` : r.getAttribute("data-key"))));

test("the list groups issues by status, in order, with counts and hides empty groups", async ({ page }) => {
  await withSnapshot(page, SMALL, ["PVT_roadmap", "PVT_other"]);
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
  await withSnapshot(page, SMALL, ["PVT_roadmap", "PVT_other"]);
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
  await withSnapshot(page, SMALL, ["PVT_roadmap", "PVT_other"]);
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
  await withSnapshot(page, SMALL, ["PVT_roadmap", "PVT_other"]);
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
  await withSnapshot(page, SMALL, ["PVT_roadmap", "PVT_other"]);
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
  await withSnapshot(page, SMALL, ["PVT_roadmap", "PVT_other"]);
  await page.goto("/");
  await pickOption(page.getByRole("combobox", { name: "Filter by label" }), "bug");
  await expect.poll(() => rowTexts(page)).toEqual(["[In progress1]", "kuxyy/pard#1"]);
  await pickOption(page.getByRole("combobox", { name: "Filter by label" }), "Any label");
  const priority = page.getByRole("combobox", { name: "Filter by priority" });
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

test("the Display menu switches the priority icons between lines and bars and keeps the choice", async ({ page }) => {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"], projects: chosen(["PVT_roadmap"]) },
    snapshot: SMALL,
    fetch: EMPTY_SNAPSHOT,
    priority_icons: "Bars",
  });
  await page.goto("/");
  const icon = issues(page).getByRole("option", { name: /pard#1 / }).locator(".priority-icon");
  // The saved choice is read on start.
  await expect(icon).toHaveAttribute("data-style", "Bars");
  await expect(icon).toHaveClass(/urgent/);

  // By keyboard: the button opens the menu on the chosen style, arrows move, Enter picks.
  await page.getByRole("button", { name: "Display" }).focus();
  await page.keyboard.press("Enter");
  const menu = page.getByRole("menu", { name: "Display" });
  // It hangs from the button's right edge, so it grows from that corner (screens/DisplayMenu.css).
  await expect(menu).toHaveCSS("transform-origin", "210px 0px");
  await expect(menu.getByRole("menuitemradio", { name: "Bars" })).toHaveAttribute("aria-checked", "true");
  await expect(menu.getByRole("menuitemradio", { name: "Bars" })).toBeFocused();
  await snap(page, "test-results/display-menu.png");
  await page.keyboard.press("ArrowDown");
  await expect(menu.getByRole("menuitemradio", { name: "Lines" })).toBeFocused();
  // The list underneath does not move while the menu has the keys.
  const before = await selected(page).getAttribute("data-key");
  await page.keyboard.press("Enter");
  await expect(menu).toHaveCount(0);
  await expect(selected(page)).toHaveAttribute("data-key", before ?? "");
  await expect(icon).toHaveAttribute("data-style", "Lines");
  await expect(page.getByRole("button", { name: "Display" })).toBeFocused();
  expect((await calls(page, "set_priority_icons")).map((c) => c.args)).toEqual([{ icons: "Lines" }]);
  await snap(page, "test-results/issue-list-lines.png");

  // Esc closes without a change; a click picks.
  await page.getByRole("button", { name: "Display" }).click();
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);
  await page.getByRole("button", { name: "Display" }).click();
  await menu.getByRole("menuitemradio", { name: "Bars" }).click();
  await expect(icon).toHaveAttribute("data-style", "Bars");
  expect(await calls(page, "set_priority_icons")).toHaveLength(2);
  await snap(page, "test-results/issue-list-bars.png");
});

/**
 * The owner's kind of Project: Status options deliberately not in the usual order, priority on a
 * field named Prioridade with Portuguese options, and a cycle field named Ciclo. Issue #9 is from
 * acme/elsewhere, a repository not chosen, and is in the Project.
 */
const MAPPED = {
  issues: [
    {
      ...issueView(1, "Review the sync"),
      updated_at: "2026-12-08T00:00:00Z",
      assignees: [
        { login: "octocat", avatar_url: AVATAR },
        { login: "kuxyy", avatar_url: "" },
      ],
    },
    { ...issueView(2, "Doing the list"), updated_at: "2026-12-07T00:00:00Z" },
    { ...issueView(3, "Backlog idea"), assignees: [{ login: "hubot", avatar_url: "" }] },
    issueView(4, "Shipped thing"),
    { ...issueView(9, "From another repository"), node_id: "I_other_9", repo: "acme/elsewhere" },
  ],
  project_items: [
    itemView(1, "PVT_pt", { Status: "Review", Prioridade: "Urgente", Ciclo: "Ciclo 2" }),
    itemView(2, "PVT_pt", { Status: "Doing", Prioridade: "Alta", Ciclo: "Ciclo 1" }),
    itemView(3, "PVT_pt", { Status: "Backlog", Prioridade: "Baixa" }),
    itemView(4, "PVT_pt", { Status: "Shipped", Prioridade: "Média", Ciclo: "Ciclo 1" }),
    { ...itemView(9, "PVT_pt", { Status: "Doing", Prioridade: "Média" }), content_id: "I_other_9" },
  ],
  projects: [
    projectView("PVT_pt", "teste marco 0", {
      status: [
        ["Review", "InProgress"],
        ["Doing", "InProgress"],
        ["Backlog", "Backlog"],
        ["Shipped", "Done"],
      ],
      priorityName: "Prioridade",
      priority: [
        ["Urgente", "Urgent"],
        ["Alta", "High"],
        ["Média", "Medium"],
        ["Baixa", "Low"],
      ],
      cycleName: "Ciclo",
      cycles: ["Ciclo 1", "Ciclo 2", "Ciclo 3"],
    }),
  ],
};

test("a Project's mapping drives the list: its Status order, Prioridade icons, the cycle filter and assignees", async ({
  page,
}) => {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"], projects: [{ id: "PVT_pt", title: "teste marco 0" }] },
    snapshot: MAPPED,
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  // The Project's own Status order, not the usual one; the issue from another repository is listed.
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
  // The markers follow each option's meaning and level.
  const group = (name: string) => issues(page).locator(".group-row", { hasText: name }).locator(".status-icon");
  await expect(group("Review")).toHaveClass(/in-progress/);
  await expect(group("Shipped")).toHaveClass(/done/);
  const row = (key: string) => issues(page).locator(`[data-key="${key}"]`);
  await expect(row("kuxyy/pard#1").getByLabel("Urgente")).toBeVisible();
  await expect(row("kuxyy/pard#1").locator(".priority-icon")).toHaveClass(/urgent/);
  await expect(row("kuxyy/pard#2").locator(".priority-icon")).toHaveClass(/high/);
  await expect(row("kuxyy/pard#3").locator(".priority-icon")).toHaveClass(/low/);
  await expect(row("acme/elsewhere#9")).toContainText("elsewhere#9");
  // One number column: titles start on one line whatever the repository's name.
  const titleX = async (key: string) => (await row(key).locator(".issue-title").boundingBox())?.x;
  // Within half a pixel: `ch` and the glyphs round differently.
  expect(await titleX("kuxyy/pard#1")).toBeCloseTo((await titleX("acme/elsewhere#9")) ?? 0, 0);
  // The listbox exposes only options: headers are hidden, each option says its group and place.
  await expect(issues(page).locator(".group-row").first()).toHaveAttribute("aria-hidden", "true");
  await expect(row("acme/elsewhere#9")).toHaveAttribute("aria-description", "Doing");
  await expect(row("acme/elsewhere#9")).toHaveAttribute("aria-posinset", "2");
  await expect(row("acme/elsewhere#9")).toHaveAttribute("aria-setsize", "5");
  await expect(row("acme/elsewhere#9").locator(".priority-icon")).toHaveClass(/medium/);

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

  // The cycle menu lists the Project's iterations in order, and filters.
  const cycle = page.getByRole("combobox", { name: "Filter by cycle" });
  await expectOptions(cycle, ["Any cycle", "No cycle", "Ciclo 1", "Ciclo 2"]);
  await pickOption(cycle, "Ciclo 1");
  await expect.poll(() => rowTexts(page)).toEqual(["[Doing1]", "kuxyy/pard#2", "[Shipped1]", "kuxyy/pard#4"]);
  await pickOption(cycle, "No cycle");
  await expect.poll(() => rowTexts(page)).toEqual(["[Doing1]", "acme/elsewhere#9", "[Backlog1]", "kuxyy/pard#3"]);
  // Esc gives the keys back to the list.
  await cycle.focus();
  await page.keyboard.press("Escape");
  await expect(issues(page)).toBeFocused();
  await pickOption(cycle, "Any cycle");
  await expect(page.getByText("5", { exact: true })).toBeVisible();
  // The priority menu offers the Portuguese values from urgent down.
  await expectOptions(page.getByRole("combobox", { name: "Filter by priority" }), [
    "Any priority",
    "No priority",
    "Urgente",
    "Alta",
    "Média",
    "Baixa",
  ]);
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
    group: "WaitingForReview",
    closing_issue_ids: [] as string[],
    url: `https://github.com/kuxyy/pard/pull/${number}`,
    created_at: "2026-12-08T10:00:00Z",
    updated_at: "2026-12-08T11:00:00Z",
    merged_at: null,
    closed_at: null,
    write: null,
    ...extra,
  };
}

const COLUMNS = {
  issues: [
    {
      ...issueView(1, "Bots: one owner for the staging push, without a shared worktree"),
      labels: [
        { name: "Hub", color: "8b949e" },
        { name: "Improvement", color: "3b82f6" },
        { name: "Bug", color: "not-a-color" },
        { name: "Docs", color: "0075ca" },
      ],
      assignees: [{ login: "octocat", avatar_url: AVATAR }],
      updated_at: "2026-12-09T12:00:00Z",
    },
    { ...issueView(2, "Agents: one place for delivery status"), updated_at: "2026-12-08T12:00:00Z" },
    { ...issueView(3, "Hub: rebuild the screen when the build is stale"), updated_at: "2026-12-07T12:00:00Z" },
  ],
  project_items: [
    itemView(1, "PVT_roadmap", { Status: "Todo", Priority: "P1" }),
    itemView(2, "PVT_roadmap", { Status: "Todo" }),
    itemView(3, "PVT_roadmap", { Status: "In progress", Priority: "P0" }),
  ],
  projects: [
    projectView("PVT_roadmap", "Roadmap", {
      status: [
        ["Todo", "Todo"],
        ["In progress", "InProgress"],
      ],
    }),
  ],
  pull_requests: [
    prView(31, { title: "Move the staging push to one owner", closing_issue_ids: ["I_1"] }),
    prView(33, { state: "merged", group: null, closing_issue_ids: ["I_1"], merged_at: "2026-12-09T00:00:00Z" }),
    prView(14, { is_draft: true, closing_issue_ids: ["I_3"] }),
  ],
};

test("a row shows priority, key, status, title, labels, linked PR, Project, assignee and date, in that order", async ({
  page,
}) => {
  await withSnapshot(page, COLUMNS);
  await page.goto("/");
  // Rows name their Project only across Projects.
  await openAllIssues(page);
  const row = issues(page).locator('[data-key="kuxyy/pard#1"]');
  await expect(row).toBeVisible();

  const columns = [
    ".priority-marker",
    ".issue-number",
    ".row-status",
    ".issue-title",
    ".row-label",
    ".row-pr",
    ".row-project",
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
  // The open PR first, the merged one counted; a draft PR shows as a draft.
  await expect(row.locator(".row-pr")).toContainText("#31");
  await expect(row.locator(".row-pr")).toContainText("+1");
  await expect(row.locator(".row-pr .pr-state-icon")).toHaveClass(/pr-state-open/);
  await expect(issues(page).locator('[data-key="kuxyy/pard#3"] .row-pr .pr-state-icon')).toHaveClass(/pr-state-draft/);
  await expect(issues(page).locator('[data-key="kuxyy/pard#2"] .row-pr')).toHaveCount(0);
  // The Project shows even with a single Project chosen.
  await expect(row.locator(".row-project")).toHaveText("Roadmap");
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
  // Rows name their Project only across Projects.
  await openAllIssues(page);
  const row = issues(page).locator('[data-key="kuxyy/pard#1"]');
  const group = row.locator(".row-labels");
  const pills = group.locator(".row-label-stack .row-pill");
  const stack = group.locator(".row-label-stack");
  const title = row.locator(".issue-title");
  await expect(pills).toHaveText(["Hub", "Improvement", "Bug", "+1", "#31+1", "Roadmap"]);
  const width = async () => (await boxOf(stack)).width;

  // At rest: narrow pills (including linked PR and Project), each over the one before.
  const rest = await width();
  expect(rest).toBeCloseTo((await boxOf(group)).width, 0);
  const [first, second] = [await boxOf(pills.nth(0)), await boxOf(pills.nth(1))];
  expect(second.width).toBeLessThanOrEqual(46);
  expect(second.x).toBeCloseTo(first.x + first.width - 12, 0);
  const [prPill, projectPill] = [await boxOf(pills.nth(4)), await boxOf(pills.nth(5))];
  expect(prPill.width).toBeLessThanOrEqual(46);
  expect(projectPill.width).toBeLessThanOrEqual(46);
  expect(projectPill.x).toBeCloseTo(prPill.x + prPill.width - 12, 0);
  // The later pill is the one painted where they overlap.
  expect(await pillAt(page, second.x + 2, second.y + second.height / 2)).toBe("Improvement");
  const titleAtRest = await boxOf(title);
  await snap(page, "test-results/issue-list-labels-stacked.png");

  await group.hover();
  // Spread: apart, whole, and right-anchored over the end of the title, which stays where it was.
  await expect.poll(async () => (await boxOf(pills.nth(1))).x - (await boxOf(pills.nth(0))).x - (await boxOf(pills.nth(0))).width).toBeCloseTo(4, 0);
  await expect
    .poll(() => pills.nth(1).locator(".row-pill-text").evaluate((e) => e.scrollWidth - e.clientWidth))
    .toBe(0);
  const spread = await boxOf(stack);
  expect(spread.width).toBeGreaterThan(rest + 40);
  expect(spread.x + spread.width).toBeCloseTo((await boxOf(group)).x + rest, 0);
  expect(spread.x).toBeLessThan(titleAtRest.x + titleAtRest.width);
  expect(await boxOf(title)).toEqual(titleAtRest);
  // Nothing clips the pill that left the group's own room.
  const spreadFirst = await boxOf(pills.nth(0));
  expect(await pillAt(page, spreadFirst.x + spreadFirst.width / 2, spreadFirst.y + spreadFirst.height / 2)).toBe("Hub");
  await snap(page, "test-results/issue-list-labels-spread.png");

  await page.mouse.move(0, 0);
  await expect.poll(width).toBeCloseTo(rest, 0);
  expect(await boxOf(title)).toEqual(titleAtRest);
});

test("only the labels themselves spread them: not the title, not the rest of the row", async ({ page }) => {
  // No motion: what a hover changes is there at once, so "nothing changed" means it.
  await page.emulateMedia({ reducedMotion: "reduce" });
  await withSnapshot(page, COLUMNS);
  await page.goto("/");
  const row = issues(page).locator('[data-key="kuxyy/pard#1"]');
  const stack = row.locator(".row-label-stack");
  const rest = (await boxOf(stack)).width;
  for (const part of [".issue-title", ".issue-date"]) {
    await row.locator(part).hover();
    expect((await boxOf(stack)).width, part).toBe(rest);
  }
  await row.locator(".row-labels").hover();
  expect((await boxOf(stack)).width).toBeGreaterThan(rest + 40);
});

test("a single pill keeps its natural width, unstacked", async ({ page }) => {
  const name = "waiting for the upstream release";
  await withSnapshot(page, {
    ...COLUMNS,
    issues: [{ ...issueView(1, "One label"), labels: [{ name, color: "0075ca" }] }],
    project_items: [],
    projects: [ROADMAP],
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
