import { expect, test, type Locator, type Page } from "@playwright/test";
import { answer, calls, emit, EMPTY_SNAPSHOT, failure, issueView, mockIpc, PENDING, tokenRgb, snap } from "./tauri-mock.ts";
import { expectSyncInfo } from "./sync-info.ts";

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

const AVAILABLE = {
  repos: [
    { full_name: "kuxyy/pard", private: false, archived: false },
    { full_name: "kuxyy/notes", private: true, archived: false },
    { full_name: "kuxyy/old-site", private: false, archived: true },
  ],
  projects: [
    { id: "PVT_roadmap", title: "Roadmap", owner: "kuxyy", closed: false, repositories: [] },
    { id: "PVT_2025", title: "Planning 2025", owner: "acme", closed: true, repositories: [] },
  ],
};

const NO_SOURCES = { repos: [] };

function signedOut(page: Page) {
  return mockIpc(page, {
    app_info: APP_INFO,
    auth_state: false,
    sign_in: { user_code: "WDJB-MJHT", verification_uri: "https://github.com/login/device", copied: true },
    sources: NO_SOURCES,
    available_sources: AVAILABLE,
    set_sources: null,
    sign_out: null,
    snapshot: EMPTY_SNAPSHOT,
    fetch: EMPTY_SNAPSHOT,
  });
}

function signedIn(page: Page, sources: unknown) {
  return mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources,
    available_sources: AVAILABLE,
    set_sources: null,
    sign_out: null,
    snapshot: EMPTY_SNAPSHOT,
    fetch: EMPTY_SNAPSHOT,
  });
}

const option = (page: Page, name: string) => page.getByRole("option", { name });

test("the sign-in artwork fills the smallest window and leaves room for the device flow", async ({ page }) => {
  const viewport = { width: 720, height: 480 };
  await page.setViewportSize(viewport);
  await signedOut(page);
  await page.goto("/");
  const landscape = page.locator(".sign-in-landscape");
  await expect(landscape).toBeVisible();
  await landscape.evaluate((image: HTMLImageElement) => image.decode());
  expect(await landscape.boundingBox()).toEqual({ x: 0, y: 0, ...viewport });
  await expect(landscape).toHaveCSS("object-fit", "cover");
  const button = page.getByRole("button", { name: "Sign in with GitHub" });
  await expect(button).toBeInViewport({ ratio: 1 });
  await button.press("Enter");
  await expect(page.getByRole("region", { name: "Device code" })).toBeInViewport({ ratio: 1 });
  await expect(landscape).toBeVisible();
});

test("sign-in shows the focus ring on keyboard navigation, not on launch", async ({ page }) => {
  await signedOut(page);
  await page.goto("/");
  const button = page.getByRole("button", { name: "Sign in with GitHub" });
  await expect(button).toBeFocused();
  await expect(button).toHaveCSS("outline-style", "none");
  await page.keyboard.press("Tab");
  await page.keyboard.press("Shift+Tab");
  await expect(button).toBeFocused();
  await expect(button).toHaveCSS("outline-style", "solid");
});

test("signing in shows the code, says it was copied and moves to the sources once approved", async ({ page }) => {
  await signedOut(page);
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "pard" })).toBeVisible();
  await expect(page.getByText("less noise. more progress.")).toBeVisible();
  await snap(page, "test-results/sign-in.png");

  await page.keyboard.press("Enter");
  await expect(page.getByLabel("Your code")).toHaveText("WDJB-MJHT");
  await expect(page.getByText("Copied to the clipboard.")).toBeVisible();
  await expect(page.getByText("Paste it in the tab that opened in your browser and approve access.")).toBeVisible();
  await expect(page.getByText("https://github.com/login/device", { exact: true })).toBeVisible();
  await snap(page, "test-results/sign-in-code.png");
  expect(await calls(page, "sign_in")).toHaveLength(1);

  await emit(page, "auth-changed", { signed_in: true, problem: null });
  await expect(page.getByRole("heading", { name: "Sources" })).toBeVisible();
});

test("a code the clipboard refused asks the user to copy it", async ({ page }) => {
  await signedOut(page);
  await page.goto("/");
  await answer(page, "sign_in", {
    user_code: "WDJB-MJHT",
    verification_uri: "https://github.com/login/device",
    copied: false,
  });
  await page.getByRole("button", { name: "Sign in with GitHub" }).click();
  await expect(page.getByText("Copy this code manually.")).toBeVisible();
  await expect(page.getByText("Copied to the clipboard.")).toHaveCount(0);
  await page.getByLabel("Your code").click();
  expect(await page.evaluate(() => window.getSelection()?.toString())).toBe("WDJB-MJHT");
});

test("a sign-in problem is shown and trying again starts a new sign-in", async ({ page }) => {
  await signedOut(page);
  await page.goto("/");
  await expect(page.getByRole("button", { name: "Sign in with GitHub" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByLabel("Your code")).toBeVisible();
  const panel = page.getByRole("region", { name: "Device code" });
  await expect(panel).toHaveCSS("backdrop-filter", /^blur\(/);
  await expect(panel).not.toHaveCSS("box-shadow", "none");

  await emit(page, "auth-changed", { signed_in: false, problem: "The code expired. Sign in again." });
  await expect(page.getByRole("alert")).toHaveText("The code expired. Sign in again.");
  await expect(page.getByRole("alert")).toHaveCSS("backdrop-filter", /^blur\(/);
  await expect(page.getByRole("alert")).not.toHaveCSS("box-shadow", "none");
  await expect(page.getByLabel("Your code")).toHaveCount(0);
  await snap(page, "test-results/sign-in-problem.png");

  await page.getByRole("button", { name: "Try again" }).click();
  await expect(page.getByLabel("Your code")).toHaveText("WDJB-MJHT");
  expect(await calls(page, "sign_in")).toHaveLength(2);
});

// Issue #37: GitHub refused the refresh while the app was in use.
test("a sign-in GitHub stops accepting takes the main screen to the sign-in, with the reason", async ({ page }) => {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    available_sources: { repos: [] },
    snapshot: { ...EMPTY_SNAPSHOT, issues: [issueView(1)] },
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  await expect(page.locator(".issue-row.active")).toBeVisible();
  await emit(page, "auth-changed", { signed_in: false, problem: "GitHub refused the sign-in. Sign in again." });
  await expect(page.getByRole("alert")).toHaveText("GitHub refused the sign-in. Sign in again.");
  await expect(page.getByRole("button", { name: "Try again" })).toBeVisible();
  await expect(page.locator(".issue-row")).toHaveCount(0);
});

test("a failed sign_in command is shown and Enter retries it", async ({ page }) => {
  await signedOut(page);
  await page.goto("/");
  await answer(page, "sign_in", failure("GitHub did not answer."));
  await expect(page.getByRole("button", { name: "Sign in with GitHub" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("alert")).toHaveText("GitHub did not answer.");

  await answer(page, "sign_in", {
    user_code: "ABCD-EFGH",
    verification_uri: "https://github.com/login/device",
    copied: true,
  });
  await page.keyboard.press("Enter");
  await expect(page.getByLabel("Your code")).toHaveText("ABCD-EFGH");
});

test("the sources list starts with nothing checked and marks private, archived and closed", async ({ page }) => {
  await signedIn(page, NO_SOURCES);
  await page.goto("/");
  await expect(option(page, "kuxyy/pard")).toBeVisible();
  await expect(page.getByRole("option", { selected: true })).toHaveCount(0);
  await expect(page.getByRole("option")).toHaveCount(3);
  await expect(page.getByText("0 chosen")).toBeVisible();
  await expect(option(page, "kuxyy/notes")).toContainText("private");
  await expect(option(page, "kuxyy/old-site")).toContainText("archived");
  // First run: nothing to go back to.
  await expect(page.getByRole("button", { name: /Back/ })).toHaveCount(0);
  await snap(page, "test-results/sources.png");
});

test("while the sources load, the empty state sits in the middle of the list's area", async ({ page }) => {
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: NO_SOURCES,
    available_sources: PENDING,
    snapshot: EMPTY_SNAPSHOT,
    fetch: EMPTY_SNAPSHOT,
  });
  await page.goto("/");
  const loading = page.getByRole("region", { name: "Loading what you can sync" });
  await expect(loading.getByRole("heading", { name: "Loading what you can sync" })).toBeVisible();
  // Centered in the area the list will fill, not a line in its top-left corner.
  const area = await page.locator(".options-area").boundingBox();
  const title = await loading.getByRole("heading").boundingBox();
  expect(area && title).toBeTruthy();
  if (area && title) {
    // Inside the area, its middle near the area's middle.
    expect(title.y).toBeGreaterThanOrEqual(area.y);
    expect(title.y + title.height).toBeLessThanOrEqual(area.y + area.height);
    expect(Math.abs(title.y + title.height / 2 - (area.y + area.height / 2))).toBeLessThan(area.height / 4);
    expect(title.x).toBeGreaterThan(area.x + area.width / 4);
  }
  await snap(page, "test-results/sources-loading.png");
});

test("sources already chosen start checked", async ({ page }) => {
  await signedIn(page, { repos: ["kuxyy/notes"] });
  await page.goto("/");
  // Sources exist, so the app opens on the main screen; Ctrl+, opens the picker.
  await expectSyncInfo(page, "Syncing 1 repository and 0 projects.");
  await page.keyboard.press("Control+Comma");
  await expect(option(page, "kuxyy/notes")).toHaveAttribute("aria-selected", "true");
  await expect(option(page, "kuxyy/pard")).toHaveAttribute("aria-selected", "false");
  await expect(page.getByText("1 chosen")).toBeVisible();

  await page.keyboard.press("Escape");
  await expectSyncInfo(page, "Syncing 1 repository and 0 projects.");
  expect(await calls(page, "set_sources")).toHaveLength(0);
});

test("the search filters the repositories and is focused with /", async ({ page }) => {
  await signedIn(page, NO_SOURCES);
  await page.goto("/");
  await expect(option(page, "kuxyy/pard")).toBeVisible();
  // The screen's keys work once the list has the focus, which it takes after the first render.
  await expect(page.getByRole("listbox", { name: "Sources" })).toBeFocused();
  await page.keyboard.press("/");
  await expect(page.getByRole("searchbox", { name: "Search sources" })).toBeFocused();
  await page.keyboard.type("kuxyy");
  await expect(page.getByRole("option")).toHaveCount(3);

  await page.keyboard.type("/pa");
  await expect(page.getByRole("option")).toHaveCount(1);
  await expect(option(page, "kuxyy/pard")).toBeVisible();
  await page.keyboard.type("zz");
  await expect(page.getByRole("option")).toHaveCount(0);
  await expect(page.getByText("No repository matches.")).toBeVisible();
});

test("Space toggles with the keyboard and Enter saves exactly what was checked", async ({ page }) => {
  await signedIn(page, NO_SOURCES);
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Sources" })).toBeFocused();

  await page.keyboard.press("Space"); // kuxyy/pard
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown"); // kuxyy/old-site
  await page.keyboard.press("Space");
  await page.keyboard.press("Space"); // and off again
  await expect(page.getByText("1 chosen")).toBeVisible();
  await expect(option(page, "kuxyy/old-site")).toHaveAttribute("aria-selected", "false");
  await snap(page, "test-results/sources-chosen.png");

  await page.keyboard.press("Enter");
  await expectSyncInfo(page, "Syncing 1 repository and 0 projects.");
  expect(await calls(page, "set_sources")).toEqual([
    { cmd: "set_sources", args: { sources: { repos: ["kuxyy/pard"] } } },
  ]);
});

test("a failed list shows the problem and retry loads it", async ({ page }) => {
  await signedIn(page, NO_SOURCES);
  await answerBeforeLoad(page, "available_sources", failure("GitHub is unreachable."));
  await page.goto("/");
  await expect(page.getByRole("alert")).toHaveText("GitHub is unreachable.");
  await snap(page, "test-results/sources-error.png");

  await answer(page, "available_sources", AVAILABLE);
  await page.getByRole("button", { name: "Retry" }).click();
  await expect(option(page, "kuxyy/pard")).toBeVisible();
});

test("the main screen shows the sync spend, failures and changed ids", async ({ page }) => {
  await signedIn(page, { repos: ["kuxyy/pard", "kuxyy/notes"] });
  await page.goto("/");
  await expectSyncInfo(page, "Waiting for the first read.");

  await emit(page, "sync-status", {
    rest_requests: 3,
    graphql_points: 2,
    failures: ["issues of kuxyy/notes: not found"],
  });
  await emit(page, "changed", { entity: "Issues", ids: ["I_1", "I_2"] });
  await emit(page, "changed", { entity: "Links", ids: ["I_3"] });

  await expectSyncInfo(page, "Syncing 2 repositories and 0 projects.");
  await expectSyncInfo(page, "Last read: 3 REST requests, 2 GraphQL points.");
  // The failure is told in the sidebar's card, and listed in the sync info.
  const card = page.getByRole("alert");
  await expect(card).toContainText("1 read failed");
  await expect(card).toContainText("issues of kuxyy/notes: not found");
  await page.getByRole("button", { name: "Sync status" }).hover();
  await expect(page.getByRole("list", { name: "Failed reads" })).toHaveText("issues of kuxyy/notes: not found");
  await expectSyncInfo(page, "3 ids changed since start.");
  await snap(page, "test-results/main.png");

  await page.locator(".sidebar").getByRole("button", { name: "pard menu" }).click();
  await page.getByRole("menuitem", { name: "Sign out" }).click();
  await expect(page.getByRole("button", { name: "Sign in with GitHub" })).toBeVisible();
  expect(await calls(page, "sign_out")).toHaveLength(1);
});

test("the main screen shows the initial read of each source, then the normal status", async ({ page }) => {
  await signedIn(page, { repos: ["kuxyy/pard"], projects: [{ id: "PVT_roadmap", title: "Roadmap" }] });
  await page.goto("/");
  await expectSyncInfo(page, "Waiting for the first read.");

  const reading = [
    { what: "issues of kuxyy/pard", phase: "Done", pages: 3, pages_total: 3, items: 250 },
    { what: "items of Project Roadmap", phase: "Reading", pages: 2, pages_total: null, items: 200 },
    { what: "links of kuxyy/pard", phase: "Waiting", pages: 0, pages_total: null, items: 0 },
  ];
  await emit(page, "initial-read-progress", { reads: reading });
  // With no issue yet, the read is shown in the empty state in the middle of the list.
  const empty = page.getByRole("listbox", { name: "Issues" }).getByRole("region", { name: "Reading your issues" });
  const list = empty.getByRole("list", { name: "Initial read" });
  await expect(list.getByRole("listitem")).toHaveText([
    /issues of kuxyy\/pard\s*done · 250 items/,
    /items of Project Roadmap\s*page 2 · 200 items/,
    /links of kuxyy\/pard\s*waiting/,
  ]);
  await expect(page.getByRole("progressbar", { name: "issues of kuxyy/pard" })).toHaveAttribute("aria-valuenow", "100");
  await expect(page.getByRole("progressbar", { name: "items of Project Roadmap" })).not.toHaveAttribute(
    "aria-valuenow",
    /.*/,
  );
  await expect(page.getByText("Waiting for the first read.")).toHaveCount(0);

  await emit(page, "initial-read-progress", {
    reads: [
      reading[0],
      { ...reading[1], phase: "Done", pages: 3, pages_total: 3, items: 230 },
      { ...reading[2], phase: "Reading", pages: 1, pages_total: 4, items: 100 },
    ],
  });
  await expect(list.getByRole("listitem").nth(2)).toContainText("page 1 of 4 · 100 items");
  await expect(page.getByRole("progressbar", { name: "links of kuxyy/pard" })).toHaveAttribute("aria-valuenow", "25");
  await snap(page, "test-results/main-initial-read.png");

  await emit(page, "initial-read-progress", {
    reads: reading.map((r) => ({ ...r, phase: "Done" })),
  });
  await emit(page, "sync-status", { rest_requests: 6, graphql_points: 8, failures: [] });
  await expect(list).toHaveCount(0);
  await expectSyncInfo(page, "Last read: 6 REST requests, 8 GraphQL points.");
});

test("with no issue after the read, the list says so in the middle and opens the sources", async ({ page }) => {
  await signedIn(page, { repos: ["kuxyy/pard"] });
  await page.goto("/");
  // Before any read ends, an empty list is still being read.
  const waiting = page.getByRole("listbox", { name: "Issues" }).getByRole("region", { name: "Reading your issues" });
  await expect(waiting).toContainText("Waiting for the first read of your sources.");
  await snap(page, "test-results/main-waiting.png");
  await emit(page, "sync-status", { rest_requests: 1, graphql_points: 0, failures: [] });
  const empty = page.getByRole("listbox", { name: "Issues" }).getByRole("region", { name: "No issues" });
  await expect(empty).toContainText("The chosen repositories have no issues yet.");
  const title = empty.getByRole("heading");
  await expect(title).toHaveCSS("font-size", "15px");
  await expect(title).toHaveCSS("font-weight", "600");
  const text = empty.getByText("The chosen repositories have no issues yet.");
  await expect(text).toHaveCSS("line-height", "20px");
  await expect(text).toHaveCSS("color", await tokenRgb(page, "--text-muted"));
  await snap(page, "test-results/main-empty.png");
  // Drawing to button, centered in the list area below the filters, both ways.
  const boxOf = async (locator: Locator) => {
    const box = await locator.boundingBox();
    if (box === null) throw new Error("no box");
    return box;
  };
  const filters = await boxOf(page.locator(".issue-list .filters"));
  const area = await boxOf(page.getByRole("listbox", { name: "Issues" }));
  const drawing = await boxOf(empty.locator(".empty-drawing"));
  const button = empty.getByRole("button", { name: /Choose sources/ });
  const last = await boxOf(button);
  expect(area.y).toBeGreaterThanOrEqual(filters.y + filters.height);
  expect(Math.abs((drawing.y + last.y + last.height) / 2 - (area.y + area.height / 2))).toBeLessThanOrEqual(2);
  for (const part of [drawing, last, await boxOf(title), await boxOf(text)]) {
    expect(Math.abs(part.x + part.width / 2 - (area.x + area.width / 2))).toBeLessThanOrEqual(2);
  }
  await empty.getByRole("button", { name: /Choose sources/ }).click();
  await expect(page.getByRole("heading", { name: "Sources" })).toBeVisible();
});

test("the store loads after sign-in and follows changed events", async ({ page }) => {
  await signedIn(page, { repos: ["kuxyy/pard"] });
  await answerBeforeLoad(page, "snapshot", { issues: [issueView(1), issueView(2)] });
  await page.goto("/");
  await expectSyncInfo(page, "2 issues loaded.");
  expect(await calls(page, "snapshot")).toHaveLength(1);

  await answer(page, "fetch", { issues: [issueView(3)] });
  await emit(page, "changed", { entity: "Issues", ids: ["I_3"] });
  await expectSyncInfo(page, "3 issues loaded.");
  expect(await calls(page, "fetch")).toEqual([{ cmd: "fetch", args: { entity: "Issues", ids: ["I_3"] } }]);

  // An id the engine no longer returns is dropped.
  await answer(page, "fetch", EMPTY_SNAPSHOT);
  await emit(page, "changed", { entity: "Issues", ids: ["I_1"] });
  await expectSyncInfo(page, "2 issues loaded.");

  // A visit to the sources that changes nothing keeps the store; new sources load it again.
  await page.keyboard.press("Control+Comma");
  await page.keyboard.press("Escape");
  await expectSyncInfo(page, "2 issues loaded.");
  expect(await calls(page, "snapshot")).toHaveLength(1);
  await page.keyboard.press("Control+Comma");
  await page.getByRole("listbox", { name: "Sources" }).focus();
  await page.keyboard.press("ArrowDown"); // kuxyy/notes
  await page.keyboard.press("Space");
  await page.keyboard.press("Enter");
  await expectSyncInfo(page, "Syncing 2 repositories and 0 projects.");
  await expectSyncInfo(page, "2 issues loaded.");
  expect(await calls(page, "snapshot")).toHaveLength(2);
});

test("a failed snapshot is shown on the main screen", async ({ page }) => {
  await signedIn(page, { repos: ["kuxyy/pard"] });
  await answerBeforeLoad(page, "snapshot", failure("cache.db is unreadable"));
  await page.goto("/");
  await expect(page.getByRole("alert")).toHaveText("cache.db is unreadable");
  await expectSyncInfo(page, "Loading issues…");
});

test("a failed fetch keeps the cached list usable and the next successful fetch clears the alert", async ({ page }) => {
  const oneIssue = { issues: [issueView(1, "Keep working")] };
  await mockIpc(page, {
    app_info: APP_INFO,
    auth_state: true,
    sources: { repos: ["kuxyy/pard"] },
    available_sources: AVAILABLE,
    set_sources: null,
    sign_out: null,
    snapshot: oneIssue,
    fetch: failure("cache.db is busy"),
  });
  await page.goto("/");
  await expect(page.getByRole("option", { name: "kuxyy/pard#1 Keep working" })).toBeVisible();

  await emit(page, "changed", { entity: "Issues", ids: ["I_1"] });
  await expect(page.getByRole("alert")).toContainText("cache.db is busy");
  await expect(page.getByRole("option", { name: "kuxyy/pard#1 Keep working" })).toBeVisible();

  await answer(page, "fetch", { issues: [issueView(1, "Updated title")] });
  await emit(page, "changed", { entity: "Issues", ids: ["I_1"] });
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect(page.getByRole("option", { name: "kuxyy/pard#1 Updated title" })).toBeVisible();
});

/** Sets an answer before the page's first command runs. */
async function answerBeforeLoad(page: Page, cmd: string, value: unknown): Promise<void> {
  await page.addInitScript(
    ([cmd, value]) => {
      window.__pardMock.answers[cmd as string] = value;
    },
    [cmd, value] as const,
  );
}

test("the source palette can search and toggle repositories without saving", async ({ page }) => {
  await signedIn(page, { repos: ["kuxyy/notes"] });
  await page.goto("/");
  await page.locator(".sidebar").getByRole("button", { name: "pard menu" }).click();
  await page.getByRole("menuitem", { name: /Sources/ }).click();
  await expect(option(page, "kuxyy/pard")).toHaveAttribute("aria-selected", "false");
  await page.keyboard.press("Control+k");
  const query = page.getByRole("combobox", { name: "Search commands" });
  await query.fill("choose kuxyy/pard");
  await expect(page.getByRole("listbox", { name: "Commands" })).toContainText("Choose kuxyy/pard");
  await query.press("Enter");
  await expect(option(page, "kuxyy/pard")).toHaveAttribute("aria-selected", "true");
  expect(await calls(page, "set_sources")).toHaveLength(0);
});
