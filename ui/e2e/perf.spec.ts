import { expect, test, type Page } from "@playwright/test";
import {
  AGENT_COMMENT,
  answer,
  calls,
  commentView,
  EMPTY_SNAPSHOT,
  emit,
  manySnapshot,
  mockIpc,
  snap,
} from "./tauri-mock.ts";
import { KEY_BUDGET_MS, medianOf, timeKey } from "./timing.ts";

// Timing-budget E2E tests (PRD targets: < 1 s offline start, < 100 ms open detail, < 50 ms
// keyboard actions). Isolated into their own Playwright project (`perf`, depending on `ui`,
// single file with serial execution) so parallel browser workers do not contend for CPU or Vite
// while budgets are measured (issue #25).

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };
const AVAILABLE = {
  repos: [{ full_name: "kuxyy/pard", private: false, archived: false }],
  projects: [{ id: "PVT_roadmap", title: "Roadmap", owner: "kuxyy", closed: false, repositories: [] }],
};
const mod = process.platform === "darwin" ? "Meta" : "Control";

function withSnapshot(page: Page, snapshot: unknown, projects = [{ id: "PVT_roadmap", title: "Roadmap" }]) {
  return mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"], projects },
    available_sources: AVAILABLE,
    set_sources: null,
    sign_out: null,
    snapshot,
    fetch: EMPTY_SNAPSHOT,
  });
}

const issues = (page: Page) => page.getByRole("listbox", { name: "Issues" });
const selected = (page: Page) => issues(page).locator('[role="option"][aria-selected="true"]');
const focused = (page: Page) => issues(page).locator(".issue-row.active");
const detail = (page: Page) => page.locator(".issue-detail");
const menu = (page: Page) => page.locator(".field-menu");
const menuOptions = (page: Page) => menu(page).getByRole("option");
const bar = (page: Page) => page.getByRole("toolbar", { name: "Bulk actions" });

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

test("offline, the app shows the list of 2,000 issues in under 1 s", async ({ page }) => {
  // Nothing may leave the machine: every request outside the dev server fails.
  const outside: string[] = [];
  await page.route(
    (url) => url.hostname !== "localhost",
    (route) => {
      outside.push(route.request().url());
      return route.abort("internetdisconnected");
    },
  );
  await withSnapshot(page, manySnapshot(2000));
  await page.goto("/");
  await page.waitForFunction(() => document.querySelector('[role="option"]') !== null, undefined, { polling: "raf" });
  const sinceNavigation = await page.evaluate(() => performance.now());
  console.log(`offline, list with 2,000 issues ${sinceNavigation.toFixed(0)} ms after navigation (Vite dev server)`);
  expect(sinceNavigation).toBeLessThan(1000);
  expect(outside).toEqual([]);
});

test("with 2,000 issues and 6,000 comments the detail opens in under 100 ms", async ({ page }) => {
  await withSnapshot(page, manySnapshot(2000, 3));
  await page.goto("/");
  await expect(selected(page)).toBeVisible();
  for (let n = 0; n < 10; n++) await page.keyboard.press("j");
  // The issue to open gets 40 more comments through a `changed`, so it opens with 43.
  const key = (await selected(page).getAttribute("data-key")) ?? "";
  const number = Number(key.slice(key.indexOf("#") + 1));
  const more = Array.from({ length: 40 }, (_, at) => commentView(100_000 + at, number, AGENT_COMMENT, 1000 + at));
  await answer(page, "fetch", { ...EMPTY_SNAPSHOT, comments: more });
  await emit(page, "changed", { entity: "Comments", ids: more.map((c) => c.node_id) });
  await expect.poll(async () => (await calls(page, "fetch")).length).toBe(1);
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));

  // Timed in the page: median of five opens from Enter keydown to the detail in the DOM.
  const median = await medianOf(
    "open an issue with 43 comments among 2,000 issues and 6,040 comments, Enter to detail in DOM",
    async (run) => {
      if (run > 0) {
        await page.keyboard.press("Escape");
        await expect(detail(page)).toHaveCount(0);
      }
      await page.evaluate(() => {
        const w = window as unknown as Record<string, number>;
        delete w.__enterAt;
        delete w.__shownAt;
        delete w.__paintedAt;
        delete w.__commentsAt;
        window.addEventListener("keydown", () => (w.__enterAt = performance.now()), { capture: true, once: true });
        const observer = new MutationObserver(() => {
          if (w.__shownAt === undefined && document.querySelector(".issue-detail h1") !== null) {
            w.__shownAt = performance.now();
            requestAnimationFrame(() => (w.__paintedAt = performance.now()));
          }
          // The comments follow in the next render (a deferred value).
          if (document.querySelectorAll(".issue-detail .comment").length === 43) {
            observer.disconnect();
            w.__commentsAt = performance.now();
          }
        });
        observer.observe(document.body, { childList: true, subtree: true });
      });
      await page.keyboard.press("Enter");
      await page.waitForFunction(() => "__paintedAt" in window && "__commentsAt" in window, undefined, { polling: "raf" });
      return page.evaluate(() => {
        const w = window as unknown as Record<string, number>;
        return (w.__shownAt ?? 0) - (w.__enterAt ?? 0);
      });
    },
  );
  await expect(detail(page).getByRole("listitem").filter({ has: page.locator(".comment-head") })).toHaveCount(43);
  expect(median).toBeLessThan(100);
  await expect(detail(page)).toBeVisible();
});

test("with 2,000 issues a status change shows in under 50 ms", async ({ page }) => {
  await withSnapshot(page, manySnapshot(2000));
  await page.goto("/");
  await expect(selected(page)).toBeVisible();
  const key = (await selected(page).getAttribute("data-key")) ?? "";

  // Timed in the page: from the Enter keydown to the focused row's new status in the DOM. Each
  // run moves the issue to the status it does not have, Done or Todo.
  const median = await medianOf("set a status with 2,000 issues, Enter to the new value in the DOM", async () => {
    const now = (await selected(page).getAttribute("aria-description")) ?? "";
    const target = now.startsWith("Done") ? "Todo" : "Done";
    await page.keyboard.press("s");
    await page.keyboard.type(target.toLowerCase());
    await expect(menuOptions(page)).toHaveText([target]);
    return timeKey(
      page,
      "Enter",
      ({ key, target }) =>
        document.querySelector(`[data-key="${key}"]`)?.getAttribute("aria-description")?.startsWith(target) === true,
      { key, target },
    );
  });
  expect(median).toBeLessThan(KEY_BUDGET_MS);
  // The focus followed the issue to its new group, in view.
  await expect(selected(page)).toHaveAttribute("data-key", key);
  await expect(selected(page)).toBeInViewport();
});

test("with 2,000 issues a new issue and an edit show in under 50 ms", async ({ page }) => {
  await withSnapshot(page, manySnapshot(2000));
  await page.goto("/");
  await expect(selected(page)).toBeVisible();

  // Timed in the page: from the Ctrl+Enter keydown to the change in the DOM. Each run saves
  // another title, and creates another issue.
  await page.keyboard.press("Enter");
  const edited = await medianOf("edit with 2,000 issues, Ctrl+Enter to the new title in the DOM", async (run) => {
    const title = `Edited title ${run}`;
    await page.keyboard.press("e");
    await page.keyboard.press("Control+a");
    await page.keyboard.type(title);
    return timeKey(
      page,
      "Control+Enter",
      (title) => document.querySelector(".issue-detail h1.detail-title")?.textContent === title,
      title,
    );
  });
  expect(edited).toBeLessThan(KEY_BUDGET_MS);
  await expect(detail(page).getByRole("heading", { level: 1 })).toHaveText("Edited title 4");

  await page.keyboard.press("Escape");
  const created = await medianOf("create with 2,000 issues, Ctrl+Enter to the new row in the DOM", async (run) => {
    const title = `Brand new issue ${run}`;
    await page.keyboard.press("c");
    await page.keyboard.type(title);
    return timeKey(
      page,
      "Control+Enter",
      (title) =>
        [...document.querySelectorAll('[data-key^="kuxyy/pard#new-"]')].some((row) => row.textContent?.includes(title)),
      title,
    );
  });
  expect(created).toBeLessThan(KEY_BUDGET_MS);
  await expect(selected(page)).toHaveAttribute("data-key", /^kuxyy\/pard#new-/);
});

test("with 2,000 issues and 6,000 comments a posted comment shows in under 50 ms", async ({ page }) => {
  await withSnapshot(page, manySnapshot(2000, 3), []);
  await page.goto("/");
  await expect(selected(page)).toBeVisible();
  const key = (await selected(page).getAttribute("data-key")) ?? "";
  await page.keyboard.press("Enter");
  const open = page.getByRole("region", { name: `Issue ${key}` });
  await expect(open).toBeVisible();
  await page.keyboard.press("r");

  // Timed in the page: from the Ctrl+Enter keydown to the new comment in the DOM. The box
  // keeps the focus after a post, so each run types and posts another comment.
  const median = await medianOf(
    "post a comment with 2,000 issues and 6,000 comments, Ctrl+Enter to the comment in the DOM",
    async (run) => {
      const text = `Timed comment ${run}`;
      await expect(open.getByRole("textbox", { name: "Comment" })).toBeFocused();
      await page.keyboard.type(text);
      return timeKey(
        page,
        `${mod}+Enter`,
        (text) => [...document.querySelectorAll(".issue-detail .comment")].some((c) => c.textContent?.includes(text)),
        text,
      );
    },
  );
  expect(median).toBeLessThan(KEY_BUDGET_MS);
});

test("bulk status change on 50 selected issues in a 2,000-issue virtualized list shows in under 50 ms", async ({ page }) => {
  await withSnapshot(page, manySnapshot(2000));
  await page.goto("/");
  await expect(focused(page)).toBeVisible();

  // Select 50 issues via keyboard (X + 49x Shift+ArrowDown), verifying virtualization holds.
  await page.keyboard.press("x");
  for (let i = 0; i < 49; i++) {
    await page.keyboard.press("Shift+ArrowDown");
  }
  await expect(bar(page).locator(".selection-count")).toHaveText("50 selected");
  // List stays virtualized (well under 60 DOM rows out of 2,000 issues).
  expect(await issues(page).locator(".issue-row, .group-row").count()).toBeLessThan(60);

  const focusedKey = (await focused(page).getAttribute("data-key")) ?? "";

  const median = await medianOf("bulk status on 50 selected issues (2,000 total), Enter to DOM", async () => {
    const now = (await focused(page).getAttribute("aria-description")) ?? "";
    const target = now.startsWith("Done") ? "Todo" : "Done";
    await page.keyboard.press("s");
    await page.keyboard.type(target.toLowerCase());
    await expect(menuOptions(page)).toHaveText([target]);
    return timeKey(
      page,
      "Enter",
      ({ key, target }) =>
        document.querySelector(`[data-key="${key}"]`)?.getAttribute("aria-description")?.startsWith(target) === true,
      { key: focusedKey, target },
    );
  });
  expect(median).toBeLessThan(KEY_BUDGET_MS);

  // Focus and selection are preserved after bulk update, and list remains virtualized.
  await expect(focused(page)).toHaveAttribute("data-key", focusedKey);
  await expect(focused(page)).toBeInViewport();
  await expect(bar(page).locator(".selection-count")).toHaveText("50 selected");
  expect(await issues(page).locator(".issue-row, .group-row").count()).toBeLessThan(60);
});
