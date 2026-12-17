import { expect, test, type Locator, type Page } from "@playwright/test";
import { answer, calls, emit, issueView, itemView, tokenRgb } from "./tauri-mock.ts";
import { prView, signedIn, STATES, stateSnapshot } from "./pr-state-mock.ts";
import { THEMES } from "./themes.ts";

// One state for an open pull request, shown on its issue (ADR-0012): what the pull request waits
// for, in one chip on the board card, the issue row and the issue's detail, whatever the status.

const row = (page: Page, key: string) => page.locator(`.issue-row[data-key="${key}"]`);
const card = (page: Page, key: string) => page.locator(`.board-card[data-key="${key}"]`);
const keyOf = (n: number) => `kuxyy/pard#${n}`;
const board = (page: Page) => page.getByRole("listbox", { name: "Issues board" });
const issues = (page: Page) => page.getByRole("listbox", { name: "Issues", exact: true });

const TONE_TOKEN: Record<string, string> = {
  success: "--check-success",
  failure: "--check-failure",
  running: "--check-running",
  queued: "--check-queued",
  muted: "--text-muted",
};

async function openList(page: Page, snapshot: Record<string, unknown>, extra: Record<string, unknown> = {}) {
  await signedIn(page, snapshot, extra);
  await page.goto("/");
  await expect(issues(page)).toBeVisible();
}

async function openBoard(page: Page, snapshot: Record<string, unknown>, extra: Record<string, unknown> = {}) {
  await openList(page, snapshot, extra);
  await page.getByRole("button", { name: "Board", exact: true }).click();
  await expect(board(page)).toBeVisible();
}

/** The color the chip's icon is drawn in. */
const iconColor = (chip: Locator) => chip.locator("svg").first().evaluate((svg) => getComputedStyle(svg).color);

for (const theme of [THEMES.find((t) => t.kind === "dark"), THEMES.find((t) => t.kind === "light")]) {
  if (theme === undefined) throw new Error("the themes have a dark and a light one");
  test.describe(`in ${theme.name}`, () => {
    // The screenshots for a person to look at are sharp: twice the pixels.
    test.use({ deviceScaleFactor: 2 });
    for (const where of ["row", "card"] as const) {
      test(`each state shows its word, its icon and its tone on a ${where}`, async ({ page }) => {
        const appearance = { theme: theme.name, ui_font: null, mono_font: null, themes: [] };
        if (where === "row") await openList(page, stateSnapshot(), { appearance });
        else await openBoard(page, stateSnapshot(), { appearance });
        for (const [i, state] of STATES.entries()) {
          const host = where === "row" ? row(page, keyOf(i + 1)) : card(page, keyOf(i + 1));
          const chip = host.locator(".pr-state-chip");
          await expect(chip, state.group).toHaveText(state.label);
          await expect(chip).toHaveAttribute("data-icon", state.icon);
          await expect(chip).toHaveAttribute("data-tone", state.tone);
          expect(await iconColor(chip), `${state.group} icon`).toBe(await tokenRgb(page, TONE_TOKEN[state.tone] ?? ""));
          // The word is never colored: it stays in text/secondary.
          await expect(chip).toHaveCSS("color", await tokenRgb(page, "--text-secondary"));
        }
        await page.screenshot({ path: `test-results/pr-state/${where === "row" ? "list" : "board"}-${theme.kind}.png` });
      });
    }
  });
}

test("an issue with no pull request has no chip, whatever its status", async ({ page }) => {
  const base = stateSnapshot();
  const plain = ["Backlog", "Todo", "In progress", "Done"].map((status, i) => ({
    issue: issueView(50 + i, `Plain ${status}`),
    item: itemView(50 + i, "PVT_roadmap", { Status: status }),
  }));
  await openList(page, {
    ...base,
    issues: [...base.issues, ...plain.map((p) => p.issue)],
    project_items: [...base.project_items, ...plain.map((p) => p.item)],
  });
  for (const p of plain) await expect(row(page, keyOf(p.issue.number))).toBeVisible();
  await expect(page.locator(".issue-row .pr-state-chip")).toHaveCount(STATES.length);
  await page.getByRole("button", { name: "Board", exact: true }).click();
  await expect(card(page, keyOf(50))).toBeVisible();
  await expect(page.locator(".board-card .pr-state-chip")).toHaveCount(STATES.length);
});

test("an In progress issue shows its pull request's state", async ({ page }) => {
  await openList(page, stateSnapshot());
  const inProgress = row(page, keyOf(3));
  await expect(inProgress).toHaveAttribute("aria-description", /In progress/);
  await expect(inProgress.locator(".pr-state-chip")).toHaveText("Changes requested");
});

test("a merged pull request keeps today's badge and gives no chip", async ({ page }) => {
  await openList(page, {
    issues: [issueView(1, "Shipped")],
    pull_requests: [prView(9, { state: "merged", group: null, closing_issue_ids: ["I_1"] })],
  });
  await expect(row(page, keyOf(1)).locator(".pr-state-chip")).toHaveCount(0);
  await expect(row(page, keyOf(1)).locator(".row-pr")).toContainText("#9");
});

test("the chip replaces the number badge while a pull request is open", async ({ page }) => {
  await openList(page, stateSnapshot());
  await expect(row(page, keyOf(1)).locator(".row-pr")).toHaveCount(0);
  await expect(row(page, keyOf(1)).locator(".pr-state-chip")).toHaveCount(1);
});

test("the row and the card say the state in their accessible description", async ({ page }) => {
  await openBoard(page, stateSnapshot());
  await expect(card(page, keyOf(2))).toHaveAttribute("aria-description", /Pull request state: Checks failed/);
  await page.getByRole("button", { name: "List", exact: true }).click();
  await expect(row(page, keyOf(2))).toHaveAttribute("aria-description", /Pull request state: Checks failed/);
  await expect(row(page, keyOf(2))).toHaveAttribute("aria-description", /Todo|Backlog|In progress|Done/);
});

test("the chip is not a tab stop in the list or the board", async ({ page }) => {
  await openList(page, stateSnapshot());
  await expect(page.locator(".issue-row .pr-state-chip").first()).toHaveAttribute("tabindex", "-1");
  await page.getByRole("button", { name: "Board", exact: true }).click();
  await expect(page.locator(".board-card .pr-state-chip").first()).toHaveAttribute("tabindex", "-1");
});

test("a click on the chip opens the pull request without selecting or opening the issue", async ({ page }) => {
  const pr = prView(1, { group: "Conflicts", merge_eligibility: "conflicting", closing_issue_ids: ["I_2"] });
  await openList(page, {
    issues: [issueView(1, "First"), issueView(2, "Second")],
    pull_requests: [pr],
  }, { pr_detail: { ...pr, summary: pr, body: "", reviews: [], comments: [], timeline: [], files: [], checks: [], load_states: {} } });
  await expect(row(page, keyOf(1))).toHaveAttribute("aria-selected", "true");
  await row(page, keyOf(2)).locator(".pr-state-chip").click();
  await expect(page.getByRole("region", { name: "Pull request kuxyy/pard#1" })).toBeVisible();
  // Not on the checks: they did not fail.
  await expect(page.getByRole("region", { name: "Checks" })).not.toBeFocused();
  // Back on the list, the first issue is still the one in focus and no detail opened.
  await page.keyboard.press("g");
  await page.keyboard.press("i");
  await expect(row(page, keyOf(1))).toHaveAttribute("aria-selected", "true");
  await expect(row(page, keyOf(2))).toHaveAttribute("aria-selected", "false");
});

test("a click on a failed pull request's chip opens it on its checks, from the card too", async ({ page }) => {
  const pr = prView(7, { group: "ChecksFailed", check_rollup: "failure", closing_issue_ids: ["I_1"] });
  await openBoard(page, { projects: [], issues: [issueView(1, "Fix the loop")], pull_requests: [pr] }, {
    pr_detail: { ...pr, summary: pr, body: "", reviews: [], comments: [], timeline: [], files: [], checks: [], load_states: {} },
  });
  await card(page, keyOf(1)).locator(".pr-state-chip").click();
  await expect(page.getByRole("region", { name: "Pull request kuxyy/pard#7" })).toBeVisible();
  await expect(page.getByRole("region", { name: "Checks" })).toBeFocused();
});

test("dragging a card still moves it, from its title and from its chip", async ({ page }) => {
  await openBoard(page, stateSnapshot());
  await card(page, keyOf(1)).locator(".board-card-title").dragTo(page.locator('.board-col[data-column="Done"]'));
  await expect.poll(async () => (await calls(page, "set_issue_field")).length).toBe(1);
  await card(page, keyOf(2)).locator(".pr-state-chip").dragTo(page.locator('.board-col[data-column="Done"]'));
  await expect.poll(async () => (await calls(page, "set_issue_field")).length).toBe(2);
});

test("several open pull requests show the one that needs attention most, then +N and a tooltip", async ({ page }) => {
  await openList(page, {
    issues: [issueView(1, "Two attempts")],
    pull_requests: [
      prView(10, { group: "ReadyToMerge", title: "Second try", closing_issue_ids: ["I_1"] }),
      prView(11, { group: "ChecksFailed", check_rollup: "failure", title: "First try", closing_issue_ids: ["I_1"] }),
      prView(12, { group: "Draft", is_draft: true, title: "Idea", closing_issue_ids: ["I_1"] }),
      prView(13, { state: "merged", group: null, title: "Old", closing_issue_ids: ["I_1"] }),
    ],
  });
  const chip = row(page, keyOf(1)).locator(".pr-state-chip");
  await expect(chip).toHaveText("Checks failed+2");
  await chip.hover();
  const tip = page.getByRole("tooltip");
  await expect(tip).toContainText("#10 Second try: Ready to merge");
  await expect(tip).toContainText("#11 First try: Checks failed");
  await expect(tip).toContainText("#12 Idea: Draft");
  await expect(tip).not.toContainText("Old");
});

test("the issue's detail lists each linked pull request with its state", async ({ page }) => {
  await openList(page, stateSnapshot());
  await row(page, keyOf(9)).dblclick();
  const linked = page.getByRole("group", { name: "Pull requests" });
  await expect(linked.locator(".pr-state-chip")).toHaveText("Checking");
  await expect(linked.locator(".pr-state-chip")).toHaveAttribute("data-pr-state", "Checking");
});

test("on a narrow window the card keeps the chip whole and the labels give way", async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 800 });
  const pr = prView(1, { group: "ChangesRequested", review_decision: "changes_requested", closing_issue_ids: ["I_1"] });
  await openBoard(page, {
    projects: [],
    issues: [
      {
        ...issueView(1, "A card with long labels"),
        labels: [
          { name: "a-rather-long-label-name", color: "d73a4a" },
          { name: "another-rather-long-one", color: "0075ca" },
        ],
      },
    ],
    pull_requests: [pr],
  });
  const measure = await card(page, keyOf(1)).evaluate((el) => {
    const box = el.getBoundingClientRect();
    const chip = el.querySelector<HTMLElement>(".pr-state-chip");
    const text = chip?.querySelector<HTMLElement>(".pill-text");
    const foot = el.querySelector<HTMLElement>(".board-card-foot");
    return {
      chipRight: chip?.getBoundingClientRect().right ?? 0,
      cardRight: box.right,
      textCut: text === null || text === undefined ? true : text.scrollWidth > text.clientWidth,
      footCut: foot === null ? true : foot.scrollWidth > foot.clientWidth,
      children: [...(foot?.children ?? [])].map((c) => c.getBoundingClientRect().right <= box.right + 0.5),
    };
  });
  expect(measure.textCut).toBe(false);
  expect(measure.footCut).toBe(false);
  expect(measure.chipRight).toBeLessThanOrEqual(measure.cardRight);
  expect(measure.children.every(Boolean)).toBe(true);
});

test("reduced motion stops the spinner of a running chip", async ({ page }) => {
  await openList(page, stateSnapshot());
  const icon = row(page, keyOf(5)).locator(".pr-state-chip svg");
  await expect(icon).toHaveCSS("animation-name", /spin/);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(icon).toHaveCSS("animation-name", "none");
});

test("a live update from running to ready changes the chip in place", async ({ page }) => {
  await openList(page, stateSnapshot());
  const chip = row(page, keyOf(5)).locator(".pr-state-chip");
  await expect(chip).toHaveText("Checks running");
  await chip.evaluate((el) => el.setAttribute("data-marker", "same"));
  const running = STATES.findIndex((s) => s.group === "ChecksRunning") + 1;
  const ready = prView(running, { group: "ReadyToMerge", closing_issue_ids: [`I_${running}`], title: "Fix Checks running" });
  await answer(page, "fetch", { issues: [], project_items: [], projects: [], comments: [], pull_requests: [ready] });
  await emit(page, "changed", { entity: "PullRequests", ids: [`PR_${running}`] });
  await expect(chip).toHaveText("Ready to merge");
  await expect(chip).toHaveAttribute("data-marker", "same");
  await expect(chip).toHaveAttribute("data-tone", "success");
});

for (const [n, minimumInView] of [[3, 0], [1, 1]] as const) {
  test(`on card #${n} every label shows readable text or is left out whole, and all stay in the description`, async ({ page }) => {
    // The column width of the board screenshots: four columns in a 1200 px window.
    await openBoard(page, stateSnapshot());
    const key = keyOf(n);
    await expect(card(page, key).locator(".pr-state-chip")).toBeVisible();
    const readings = await card(page, key).evaluate((el) => {
      const area = el.querySelector<HTMLElement>(".board-card-labels");
      const areaBox = area?.getBoundingClientRect();
      const pills = [...el.querySelectorAll<HTMLElement>(".board-card-label")].map((pill) => {
        const box = pill.getBoundingClientRect();
        const textEl = pill.querySelector<HTMLElement>(".pill-text");
        const text = textEl?.getBoundingClientRect();
        const truncated = textEl !== null && textEl.scrollWidth > textEl.clientWidth;
        // In view: inside the one-pill-high area, whole; a wrapped pill sits below it.
        const inView =
          areaBox !== undefined && box.width > 0 && box.top >= areaBox.top - 0.5 && box.bottom <= areaBox.bottom + 0.5;
        const cutSideways =
          areaBox !== undefined && (box.left < areaBox.left - 0.5 || box.right > areaBox.right + 0.5);
        return { inView, textWidth: text?.width ?? 0, truncated, cutSideways, blankRight: box.right - (text?.right ?? 0) };
      });
      const foot = el.querySelector<HTMLElement>(".board-card-foot");
      return { pills, footCut: foot === null ? true : foot.scrollWidth > foot.clientWidth };
    });
    expect(readings.footCut).toBe(false);
    const inView = readings.pills.filter((p) => p.inView);
    expect(inView.length).toBeGreaterThanOrEqual(minimumInView);
    for (const pill of inView) {
      // At least 24 px of text, or the whole name when it is shorter than that.
      if (pill.truncated) expect(pill.textWidth).toBeGreaterThanOrEqual(24);
      else expect(pill.textWidth).toBeGreaterThan(0);
      expect(pill.cutSideways).toBe(false);
      // The pill hugs its name: the 8 px side padding and the border, no blank after it.
      expect(pill.blankRight).toBeLessThanOrEqual(9.5);
    }
    // Nothing is lost silently: the description names every label.
    await expect(card(page, key)).toHaveAttribute("aria-description", /Labels: bug, ui/);
  });
}

test("on a card too narrow for any label the labels leave the line and the chip stays whole", async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 800 });
  await openBoard(page, stateSnapshot());
  const key = keyOf(3);
  const chip = card(page, key).locator(".pr-state-chip .pill-text");
  expect(await chip.evaluate((e) => e.scrollWidth <= e.clientWidth)).toBe(true);
  const visible = await card(page, key).locator(".board-card-label").evaluateAll((pills) =>
    pills.filter((p) => {
      const area = p.closest(".board-card-labels")?.getBoundingClientRect();
      const box = p.getBoundingClientRect();
      return area !== undefined && box.width > 0 && box.top >= area.top - 0.5 && box.bottom <= area.bottom + 0.5;
    }).map((p) => p.querySelector(".pill-text")?.getBoundingClientRect().width ?? 0),
  );
  for (const width of visible) expect(width).toBeGreaterThanOrEqual(24);
  await expect(card(page, key)).toHaveAttribute("aria-description", /Labels: bug, ui/);
});
