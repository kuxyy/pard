import { expect, test, type Page } from "@playwright/test";
import { AVATAR, calls, EMPTY_SNAPSHOT, issueView, itemView, manySnapshot, mockIpc, projectView, snap } from "./tauri-mock.ts";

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
  projects: [],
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
  // The key shows in a chip while the field is empty and idle, not typed into the placeholder.
  await expect(filter).toHaveAttribute("placeholder", "Filter by title");
  const key = page.locator(".filters .search-key");
  await expect(key).toBeVisible();

  await page.keyboard.press("/");
  await expect(filter).toBeFocused();
  await expect(key).toBeHidden();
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
  await page.getByRole("combobox", { name: "Filter by label" }).selectOption("bug");
  await expect.poll(() => rowTexts(page)).toEqual(["[In progress1]", "kuxyy/pard#1"]);
  await page.getByRole("combobox", { name: "Filter by label" }).selectOption("Any label");
  const priority = page.getByRole("combobox", { name: "Filter by priority" });
  await priority.selectOption("No priority");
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

test("2,000 issues keep only the visible rows in the DOM and the focus in view", async ({ page }) => {
  await withSnapshot(page, manySnapshot(2000));
  await page.goto("/");
  await page.waitForFunction(() => document.querySelector('[role="option"]') !== null, undefined, { polling: "raf" });
  const timing = await page.evaluate(() => ({
    sinceNavigation: performance.now(),
    sinceSnapshot: performance.now() - (window.__pardMock.answeredAt.snapshot ?? 0),
  }));
  console.log(
    `first list render with 2,000 issues: ${timing.sinceSnapshot.toFixed(0)} ms after the snapshot answered, ` +
      `${timing.sinceNavigation.toFixed(0)} ms after navigation (Vite dev server)`,
  );
  expect(timing.sinceSnapshot).toBeLessThan(1000);

  await expect(page.getByText("2000", { exact: true })).toBeVisible();
  const domRows = () => issues(page).locator(".issue-row, .group-row").count();
  expect(await domRows()).toBeLessThan(60);
  await snap(page, "test-results/issue-list-2000.png");

  // Thirty rows down: the focus scrolled into view and the DOM still holds only a window.
  for (let n = 0; n < 30; n++) await page.keyboard.press("j");
  const focusedRow = selected(page);
  await expect(focusedRow).toBeInViewport({ ratio: 1 });
  expect(await domRows()).toBeLessThan(60);

  // The bottom of the list renders the last rows, and back to the top.
  await issues(page).evaluate((el) => (el.scrollTop = el.scrollHeight));
  await expect(issues(page).locator(".issue-row").last()).toBeInViewport();
  expect(await domRows()).toBeLessThan(60);
  for (let n = 0; n < 31; n++) await page.keyboard.press("k");
  await expect(selected(page)).toBeInViewport({ ratio: 1 });
  await expect(issues(page).locator(".group-row").first()).toBeInViewport();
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

  // Assignees: 14 px avatars after the date, the initial without a picture; the row stays 44 px.
  const avatars = row("kuxyy/pard#1").getByLabel("Assigned to octocat, kuxyy");
  await expect(avatars.locator("img.avatar")).toHaveAttribute("src", AVATAR);
  await expect(avatars.locator(".avatar-initial")).toHaveText("K");
  expect((await avatars.locator(".avatar").first().boundingBox())?.width).toBe(14);
  expect((await avatars.locator(".avatar").first().boundingBox())?.height).toBe(14);
  expect((await row("kuxyy/pard#1").boundingBox())?.height).toBe(44);
  await expect(row("kuxyy/pard#3").getByLabel("Assigned to hubot")).toHaveText("H");
  await expect(row("kuxyy/pard#2").locator(".row-assignees")).toHaveCount(0);
  await snap(page, "test-results/issue-list-mapped.png");

  // The cycle menu lists the Project's iterations in order, and filters.
  const cycle = page.getByRole("combobox", { name: "Filter by cycle" });
  await expect(cycle.locator("option")).toHaveText(["Any cycle", "No cycle", "Ciclo 1", "Ciclo 2"]);
  await cycle.selectOption("Ciclo 1");
  await expect.poll(() => rowTexts(page)).toEqual(["[Doing1]", "kuxyy/pard#2", "[Shipped1]", "kuxyy/pard#4"]);
  await cycle.selectOption("No cycle");
  await expect.poll(() => rowTexts(page)).toEqual(["[Doing1]", "acme/elsewhere#9", "[Backlog1]", "kuxyy/pard#3"]);
  // Esc gives the keys back to the list.
  await cycle.focus();
  await page.keyboard.press("Escape");
  await expect(issues(page)).toBeFocused();
  await cycle.selectOption("Any cycle");
  await expect(page.getByText("5", { exact: true })).toBeVisible();
  // The priority menu offers the Portuguese values from urgent down.
  await expect(page.getByRole("combobox", { name: "Filter by priority" }).locator("option")).toHaveText([
    "Any priority",
    "No priority",
    "Urgente",
    "Alta",
    "Média",
    "Baixa",
  ]);
});
