import { expect, test, type Page } from "@playwright/test";
import { answer, calls, EMPTY_SNAPSHOT, failure, inboxView, issueView, mockIpc } from "./tauri-mock.ts";

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

const issueTarget = (number: number) => ({ kind: "Issue", repo: "kuxyy/pard", repo_id: null, issue_id: null, number });

// Newest first: review (12:00), check (11:00), mention (10:00), run (09:00).
const ROWS = [
  inboxView("201", "Fix the sync loop", "2026-12-09T10:00:00Z", { target: issueTarget(1) }),
  inboxView("alert:check_failed:PR_7:abc:1", "Sync status bar", "2026-12-09T11:00:00Z", {
    state_key: "local:check_failed:PR_7",
    thread_id: null,
    source: "PullRequestCheck",
    reason: "check_failed",
    detail: "test / unit",
  }),
  inboxView("202", "Review the Inbox", "2026-12-09T12:00:00Z", { reason: "review_requested", target: issueTarget(9) }),
  inboxView("alert:run_failed:RUN_1:1", "CI", "2026-12-09T09:00:00Z", {
    state_key: "local:run_failed:RUN_1",
    thread_id: null,
    source: "ActionsRun",
    reason: "run_failed",
    unread: false,
  }),
];

async function openInbox(page: Page, rows: unknown[] = ROWS) {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"], projects: [] },
    available_sources: { repos: [], projects: [] },
    set_sources: null,
    sign_out: null,
    snapshot: { ...EMPTY_SNAPSHOT, issues: [issueView(1, "Fix the sync loop")], inbox: rows },
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Issues" })).toBeVisible();
  await page.keyboard.press("g");
  await page.keyboard.press("n");
  await expect(inbox(page)).toBeFocused();
}

const inbox = (page: Page) => page.getByRole("listbox", { name: "Inbox" });
const keys = (page: Page) =>
  page.locator(".inbox-list .inbox-row").evaluateAll((rows) => rows.map((r) => r.getAttribute("data-key")));
const active = (page: Page) => page.locator(".inbox-row.active").getAttribute("data-key");

test("G N shows the Inbox newest first; J moves and U marks the focused row read", async ({ page }) => {
  await openInbox(page);
  await expect.poll(() => keys(page)).toEqual(["202", "alert:check_failed:PR_7:abc:1", "201", "alert:run_failed:RUN_1:1"]);
  await expect(page.getByText("3 unread")).toBeVisible();
  expect(await active(page)).toBe("202");

  await page.keyboard.press("j");
  expect(await active(page)).toBe("alert:check_failed:PR_7:abc:1");
  await page.keyboard.press("u");
  await expect(page.locator(".inbox-row.active")).not.toHaveClass(/unread/);
  await expect(page.getByText("2 unread")).toBeVisible();
  expect((await calls(page, "mark_inbox_read")).map((c) => c.args)).toEqual([
    { key: "alert:check_failed:PR_7:abc:1", observedRevision: "2026-12-09T11:00:00Z" },
  ]);
  await expect(inbox(page)).toBeFocused();
});

test("a refused read comes back unread and says why", async ({ page }) => {
  await openInbox(page);
  await answer(page, "mark_inbox_read", failure("GitHub refused the read"));
  await answer(page, "fetch", { ...EMPTY_SNAPSHOT, inbox: [ROWS[2]] });
  await page.keyboard.press("u");
  await expect(page.getByRole("status").filter({ hasText: "GitHub refused the read" })).toBeVisible();
  await expect(page.locator(".inbox-row.active")).toHaveClass(/unread/);
  expect((await calls(page, "fetch")).map((c) => c.args)).toContainEqual({ entity: "Inbox", ids: ["202"] });
});

test("H snoozes: the row leaves, focus goes to the next row, and Z brings it back", async ({ page }) => {
  await openInbox(page);
  await page.keyboard.press("h");
  const menu = page.getByRole("menu", { name: "Snooze until" });
  await expect(menu).toBeFocused();
  await page.keyboard.press("j");
  await page.keyboard.press("Enter");
  await expect(menu).toBeHidden();
  await expect.poll(() => keys(page)).toEqual(["alert:check_failed:PR_7:abc:1", "201", "alert:run_failed:RUN_1:1"]);
  expect(await active(page)).toBe("alert:check_failed:PR_7:abc:1");
  await expect(inbox(page)).toBeFocused();
  const [snooze] = await calls(page, "snooze_inbox");
  const { stateKey, untilMs } = snooze?.args as { stateKey: string; untilMs: number };
  expect(stateKey).toBe("thread:202");
  expect(untilMs).toBeGreaterThan(Date.now());

  await page.keyboard.press("z");
  await expect.poll(() => keys(page)).toEqual(["202", "alert:check_failed:PR_7:abc:1", "201", "alert:run_failed:RUN_1:1"]);
  expect(await active(page)).toBe("202");
  expect((await calls(page, "unsnooze_inbox")).map((c) => c.args)).toEqual([{ stateKey: "thread:202" }]);
});

test("M mutes; the last row hands focus back, then the empty state; Shift+H shows and unmutes", async ({ page }) => {
  await openInbox(page, [ROWS[0], ROWS[1], ROWS[2]]);
  await page.keyboard.press("End");
  expect(await active(page)).toBe("201");
  await page.keyboard.press("m");
  await expect.poll(() => keys(page)).toEqual(["202", "alert:check_failed:PR_7:abc:1"]);
  // The previous row, not the first one.
  expect(await active(page)).toBe("alert:check_failed:PR_7:abc:1");
  expect((await calls(page, "mute_inbox")).map((c) => c.args)).toEqual([{ stateKey: "thread:201" }]);

  await page.keyboard.press("m");
  expect(await active(page)).toBe("202");
  await page.keyboard.press("m");
  await expect(page.getByRole("region", { name: "Nothing needs you" })).toBeVisible();
  await expect(inbox(page)).toBeFocused();

  await page.keyboard.press("Shift+H");
  const hidden = page.getByRole("listbox", { name: "Hidden Inbox items" });
  await expect(hidden).toBeFocused();
  await expect(hidden.getByRole("option")).toHaveCount(3);
  await expect(hidden.getByRole("option").first()).toHaveAccessibleDescription(/Muted/);
  await page.keyboard.press("m");
  expect((await calls(page, "unmute_inbox")).map((c) => c.args)).toEqual([{ stateKey: "thread:202" }]);
  await expect(hidden.getByRole("option")).toHaveCount(2);
  await page.keyboard.press("Shift+H");
  await expect.poll(() => keys(page)).toEqual(["202"]);
});

test("Enter opens an issue target; a missing destination keeps focus on the row", async ({ page }) => {
  await openInbox(page);
  // 202 points at kuxyy/pard#9, which is not in the chosen sources.
  await page.keyboard.press("Enter");
  await expect(page.getByRole("status").filter({ hasText: "kuxyy/pard#9 is not in your chosen sources." })).toBeVisible();
  expect(await active(page)).toBe("202");
  await expect(inbox(page)).toBeFocused();

  // The check alert has no target.
  await page.keyboard.press("j");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("status").filter({ hasText: "nothing to open" })).toBeVisible();
  expect(await active(page)).toBe("alert:check_failed:PR_7:abc:1");

  await page.keyboard.press("j");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("region", { name: "Issue kuxyy/pard#1" })).toBeVisible();
  expect(await calls(page, "mark_inbox_read")).toEqual([]);
});
