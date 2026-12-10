import { expect, test, type Page } from "@playwright/test";
import { answer, calls, emit, EMPTY_SNAPSHOT, failure, issueView, mockIpc } from "./tauri-mock.ts";

const APP_INFO = { name: "pard", header: "less noise. more progress.", version: "0.1.0" };

const AVAILABLE = {
  repos: [
    { full_name: "kuxyy/pard", private: false, archived: false },
    { full_name: "kuxyy/notes", private: true, archived: false },
    { full_name: "kuxyy/old-site", private: false, archived: true },
  ],
  projects: [
    { id: "PVT_roadmap", title: "Roadmap", owner: "kuxyy", closed: false },
    { id: "PVT_2025", title: "Planning 2025", owner: "acme", closed: true },
  ],
};

const NO_SOURCES = { repos: [], projects: [] };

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

test("signing in shows the code, says it was copied and moves to the sources once approved", async ({ page }) => {
  await signedOut(page);
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "pard" })).toBeVisible();
  await expect(page.getByText("less noise. more progress.")).toBeVisible();
  await page.screenshot({ path: "test-results/sign-in.png" });

  await page.keyboard.press("Enter");
  await expect(page.getByLabel("Your code")).toHaveText("WDJB-MJHT");
  await expect(page.getByText("Copied to the clipboard.")).toBeVisible();
  await expect(page.getByText("github.com/login/device opened in your browser", { exact: false })).toBeVisible();
  await expect(page.getByText("https://github.com/login/device", { exact: true })).toBeVisible();
  await page.screenshot({ path: "test-results/sign-in-code.png" });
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
  await expect(page.getByText("Copy it", { exact: false })).toBeVisible();
  await expect(page.getByText("Copied to the clipboard.")).toHaveCount(0);
});

test("a sign-in problem is shown and trying again starts a new sign-in", async ({ page }) => {
  await signedOut(page);
  await page.goto("/");
  await expect(page.getByRole("button", { name: "Sign in with GitHub" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByLabel("Your code")).toBeVisible();

  await emit(page, "auth-changed", { signed_in: false, problem: "The code expired. Sign in again." });
  await expect(page.getByRole("alert")).toHaveText("The code expired. Sign in again.");
  await expect(page.getByLabel("Your code")).toHaveCount(0);
  await page.screenshot({ path: "test-results/sign-in-problem.png" });

  await page.getByRole("button", { name: "Try again" }).click();
  await expect(page.getByLabel("Your code")).toHaveText("WDJB-MJHT");
  expect(await calls(page, "sign_in")).toHaveLength(2);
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
  await expect(page.getByRole("option")).toHaveCount(5);
  await expect(page.getByText("0 chosen")).toBeVisible();
  await expect(option(page, "kuxyy/notes")).toContainText("private");
  await expect(option(page, "kuxyy/old-site")).toContainText("archived");
  await expect(option(page, "Planning 2025")).toContainText("closed");
  // First run: nothing to go back to.
  await expect(page.getByRole("button", { name: /Back/ })).toHaveCount(0);
  await page.screenshot({ path: "test-results/sources.png" });
});

test("sources already chosen start checked", async ({ page }) => {
  await signedIn(page, { repos: ["kuxyy/notes"], projects: ["PVT_roadmap"] });
  await page.goto("/");
  // Sources exist, so the app opens on the main screen; Ctrl+, opens the picker.
  await expect(page.getByText("Syncing 1 repository and 1 Project.")).toBeVisible();
  await page.keyboard.press("Control+Comma");
  await expect(option(page, "kuxyy/notes")).toHaveAttribute("aria-selected", "true");
  await expect(option(page, "Roadmap")).toHaveAttribute("aria-selected", "true");
  await expect(option(page, "kuxyy/pard")).toHaveAttribute("aria-selected", "false");
  await expect(page.getByText("2 chosen")).toBeVisible();

  await page.keyboard.press("Escape");
  await expect(page.getByText("Syncing 1 repository and 1 Project.")).toBeVisible();
  expect(await calls(page, "set_sources")).toHaveLength(0);
});

test("the search filters both lists and is focused with /", async ({ page }) => {
  await signedIn(page, NO_SOURCES);
  await page.goto("/");
  await expect(option(page, "kuxyy/pard")).toBeVisible();
  // The screen's keys work once the list has the focus, which it takes after the first render.
  await expect(page.getByRole("listbox", { name: "Sources" })).toBeFocused();
  await page.keyboard.press("/");
  await expect(page.getByRole("searchbox", { name: "Search sources" })).toBeFocused();
  await page.keyboard.type("kuxyy");
  await expect(page.getByRole("option")).toHaveCount(4);
  await expect(option(page, "Planning 2025")).toHaveCount(0);

  await page.keyboard.type(" road");
  await expect(page.getByRole("option")).toHaveCount(1);
  await expect(option(page, "Roadmap")).toBeVisible();
  await expect(page.getByText("No repository matches.")).toBeVisible();
});

test("Space toggles with the keyboard and Enter saves exactly what was checked", async ({ page }) => {
  await signedIn(page, NO_SOURCES);
  await page.goto("/");
  await expect(page.getByRole("listbox", { name: "Sources" })).toBeFocused();

  await page.keyboard.press("Space"); // kuxyy/pard
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown"); // Roadmap
  await page.keyboard.press("Space");
  await page.keyboard.press("ArrowDown"); // Planning 2025
  await page.keyboard.press("Space");
  await page.keyboard.press("Space"); // and off again
  await expect(page.getByText("2 chosen")).toBeVisible();
  await expect(option(page, "Planning 2025")).toHaveAttribute("aria-selected", "false");
  await page.screenshot({ path: "test-results/sources-chosen.png" });

  await page.keyboard.press("Enter");
  await expect(page.getByText("Syncing 1 repository and 1 Project.")).toBeVisible();
  expect(await calls(page, "set_sources")).toEqual([
    { cmd: "set_sources", args: { sources: { repos: ["kuxyy/pard"], projects: ["PVT_roadmap"] } } },
  ]);
});

test("a failed list shows the problem and retry loads it", async ({ page }) => {
  await signedIn(page, NO_SOURCES);
  await answerBeforeLoad(page, "available_sources", failure("GitHub is unreachable."));
  await page.goto("/");
  await expect(page.getByRole("alert")).toHaveText("GitHub is unreachable.");
  await page.screenshot({ path: "test-results/sources-error.png" });

  await answer(page, "available_sources", AVAILABLE);
  await page.getByRole("button", { name: "Retry" }).click();
  await expect(option(page, "kuxyy/pard")).toBeVisible();
});

test("the main screen shows the sync spend, failures and changed ids", async ({ page }) => {
  await signedIn(page, { repos: ["kuxyy/pard", "kuxyy/notes"], projects: [] });
  await page.goto("/");
  await expect(page.getByText("Waiting for the first read.")).toBeVisible();

  await emit(page, "sync-status", {
    rest_requests: 3,
    graphql_points: 2,
    failures: ["issues of kuxyy/notes: not found"],
  });
  await emit(page, "changed", { entity: "Issues", ids: ["I_1", "I_2"] });
  await emit(page, "changed", { entity: "Links", ids: ["I_3"] });

  await expect(page.getByText("Syncing 2 repositories and 0 Projects.")).toBeVisible();
  await expect(page.getByText("Last read: 3 REST requests, 2 GraphQL points.")).toBeVisible();
  await expect(page.getByRole("list", { name: "Failed reads" })).toHaveText("issues of kuxyy/notes: not found");
  await expect(page.getByText("3 ids changed since start.")).toBeVisible();
  await page.screenshot({ path: "test-results/main.png" });

  await page.getByRole("button", { name: "Sign out" }).click();
  await expect(page.getByRole("button", { name: "Sign in with GitHub" })).toBeVisible();
  expect(await calls(page, "sign_out")).toHaveLength(1);
});

test("the main screen shows the initial read of each source, then the normal status", async ({ page }) => {
  await signedIn(page, { repos: ["kuxyy/pard"], projects: ["PVT_roadmap"] });
  await page.goto("/");
  await expect(page.getByText("Waiting for the first read.")).toBeVisible();

  const reading = [
    { what: "issues of kuxyy/pard", phase: "Done", pages: 3, pages_total: 3, items: 250 },
    { what: "items of Project PVT_roadmap", phase: "Reading", pages: 2, pages_total: null, items: 200 },
    { what: "links of kuxyy/pard", phase: "Waiting", pages: 0, pages_total: null, items: 0 },
  ];
  await emit(page, "initial-read-progress", { reads: reading });
  // With no issue yet, the read is shown in the empty state in the middle of the list.
  const empty = page.getByRole("listbox", { name: "Issues" }).getByRole("region", { name: "Reading your issues" });
  const list = empty.getByRole("list", { name: "Initial read" });
  await expect(list.getByRole("listitem")).toHaveText([
    /issues of kuxyy\/pard\s*done · 250 items/,
    /items of Project PVT_roadmap\s*page 2 · 200 items/,
    /links of kuxyy\/pard\s*waiting/,
  ]);
  await expect(page.getByRole("progressbar", { name: "issues of kuxyy/pard" })).toHaveAttribute("aria-valuenow", "100");
  await expect(page.getByRole("progressbar", { name: "items of Project PVT_roadmap" })).not.toHaveAttribute(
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
  await page.screenshot({ path: "test-results/main-initial-read.png" });

  await emit(page, "initial-read-progress", {
    reads: reading.map((r) => ({ ...r, phase: "Done" })),
  });
  await emit(page, "sync-status", { rest_requests: 6, graphql_points: 8, failures: [] });
  await expect(list).toHaveCount(0);
  await expect(page.getByText("Last read: 6 REST requests, 8 GraphQL points.")).toBeVisible();
});

test("with no issue after the read, the list says so in the middle and opens the sources", async ({ page }) => {
  await signedIn(page, { repos: ["kuxyy/pard"], projects: [] });
  await page.goto("/");
  // Before any read ends, an empty list is still being read.
  const waiting = page.getByRole("listbox", { name: "Issues" }).getByRole("region", { name: "Reading your issues" });
  await expect(waiting).toContainText("Waiting for the first read of your sources.");
  await page.screenshot({ path: "test-results/main-waiting.png" });
  await emit(page, "sync-status", { rest_requests: 1, graphql_points: 0, failures: [] });
  const empty = page.getByRole("listbox", { name: "Issues" }).getByRole("region", { name: "No issues" });
  await expect(empty).toContainText("The chosen repositories and Projects have no issues yet.");
  await page.screenshot({ path: "test-results/main-empty.png" });
  await empty.getByRole("button", { name: /Choose sources/ }).click();
  await expect(page.getByRole("heading", { name: "Sources" })).toBeVisible();
});

test("the store loads after sign-in and follows changed events", async ({ page }) => {
  await signedIn(page, { repos: ["kuxyy/pard"], projects: [] });
  await answerBeforeLoad(page, "snapshot", { issues: [issueView(1), issueView(2)], project_items: [] });
  await page.goto("/");
  await expect(page.getByText("2 issues loaded.")).toBeVisible();
  expect(await calls(page, "snapshot")).toHaveLength(1);

  await answer(page, "fetch", { issues: [issueView(3)], project_items: [] });
  await emit(page, "changed", { entity: "Issues", ids: ["I_3"] });
  await expect(page.getByText("3 issues loaded.")).toBeVisible();
  expect(await calls(page, "fetch")).toEqual([{ cmd: "fetch", args: { entity: "Issues", ids: ["I_3"] } }]);

  // An id the engine no longer returns is dropped.
  await answer(page, "fetch", EMPTY_SNAPSHOT);
  await emit(page, "changed", { entity: "Issues", ids: ["I_1"] });
  await expect(page.getByText("2 issues loaded.")).toBeVisible();

  // A visit to the sources that changes nothing keeps the store; new sources load it again.
  await page.keyboard.press("Control+Comma");
  await page.keyboard.press("Escape");
  await expect(page.getByText("2 issues loaded.")).toBeVisible();
  expect(await calls(page, "snapshot")).toHaveLength(1);
  await page.keyboard.press("Control+Comma");
  await page.getByRole("listbox", { name: "Sources" }).focus();
  await page.keyboard.press("ArrowDown"); // kuxyy/notes
  await page.keyboard.press("Space");
  await page.keyboard.press("Enter");
  await expect(page.getByText("Syncing 2 repositories and 0 Projects.")).toBeVisible();
  await expect(page.getByText("2 issues loaded.")).toBeVisible();
  expect(await calls(page, "snapshot")).toHaveLength(2);
});

test("a failed snapshot is shown on the main screen", async ({ page }) => {
  await signedIn(page, { repos: ["kuxyy/pard"], projects: [] });
  await answerBeforeLoad(page, "snapshot", failure("cache.db is unreadable"));
  await page.goto("/");
  await expect(page.getByRole("alert")).toHaveText("cache.db is unreadable");
  await expect(page.getByText("Loading issues…")).toBeVisible();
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
